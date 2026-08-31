//! The fader: one control, drawn to whatever box it is given.
//!
//! It is handed a position in whatever integer steps its caller works in, it
//! owns that position while a hand is on it, and it reports where it has been
//! moved to. Everything about what the number *means* — decibels, a parameter's
//! unit, where unity is — stays with the caller, which is what lets one
//! component serve a gain, a trim and a plugin's threshold alike.
//!
//! Named for the gesture rather than for the job, because a fader is only one
//! of the things drawn this way — and because [`Fader`] is already the gain,
//! mute and solo a strip carries, and one word meaning two things in one file
//! is a rename waiting to happen.
//!
//! [`Fader`]: crate::state::Fader
//!
//! # Why this is not an `<input type="range">`
//!
//! It was one, on both surfaces, and what it cost was every question of size.
//! A range element's thumb is a browser pseudo-element — `::-webkit-slider-thumb`
//! and `::-moz-range-thumb`, one rule each — which can be given a width and a
//! height and nothing else: not a size that follows the element's own, not two
//! layers, not a position expressed in the travel it is standing in. So the
//! thumb was a fixed 56 by 28 pixels, the scale beside it was a drawing scaled
//! to that height, and the group had to be pinned at exactly the height the
//! artwork was cut for (`$fader-height`, 400px) or its own picture clipped.
//! A fader on a control surface was therefore the mixer's fader with an
//! `aspect-ratio` holding it to the strip's proportions, which is a cell of
//! whatever size somebody chose being told what shape it may be.
//!
//! Owning the pointer instead costs the keyboard handling and the focus ring
//! that came free, and buys the two things this control is actually about: a
//! thumb sized from the box it is in, and a scale laid out from
//! [`api::fader::FADER_STEPS`] rather than drawn against it by hand. The old
//! `notches.svg` was that drawing, and its marks agreed with the taper to
//! within a pixel — which is a fact nothing checked and nothing would have said
//! had the table been relaid.
//!
//! # The travel, and the meters beside it
//!
//! The thumb is **centred on its position** rather than travelling between two
//! ends inset by its own height, and the travel is inset by [`TRAVEL_INSET`] at
//! each end so that a thumb standing on either extreme is still inside the box.
//! That inset is the same one `controls > .meter` is given, so a fader and the
//! meters it is read against are two readings on one axis at every size — which
//! is the whole claim the group makes about itself.

use std::fmt::Write;

use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement};
use yew::prelude::*;

use crate::Global;
use crate::components::{ControlAddress, RangeStrip};
use crate::gain;
use crate::knob::Knob;
use crate::state::Listener;
use crate::ui::SizeWatch;
use crate::wheel::Notch;

/// Where the travel begins and ends, as a share of the box.
const TRAVEL_INSET: f64 = 0.07;

/// How much of the travel the thumb is allowed to take.
const THUMB_OF_HEIGHT: f64 = TRAVEL_INSET * 2.0;

/// And how tall it stands against the width it is drawn at, which is what it
/// does everywhere there is room: at the mixer's own proportions the two answers
/// meet, which is where the numbers come from.
const THUMB_OF_WIDTH: f64 = 1.08;

/// How wide the thumb stands against its own height.
const THUMB_RATIO: f64 = 0.5;

/// The corner of the cap, as a share of its *height*.
const THUMB_CORNER: f64 = 13.0 / 400.0;

/// The smallest a thumb may be drawn. Below this it is not something a hand
/// could take hold of, and a fader too small to work is better drawn as a bar
/// that says where it stands.
const THUMB_MIN: f64 = 6.0;

/// How close two marks of the scale may stand before the second is given up, in
/// pixels. A mark is a rule one to three pixels thick, so this is about the
/// *gap*: below it a ladder reads as one hatched block rather than as a scale,
/// and a scale nobody can count is a scale that is only texture.
const MARK_GAP: f64 = 6.0;

/// The same for the numbers, as a multiple of the size they are set at.
const LABEL_GAP: f64 = 1.35;

/// The label column, as a share of the width, and the two tick lengths.
const LABEL_COLUMN: f64 = 0.28;
const MAJOR_LENGTH: f64 = 0.43;
const MINOR_LENGTH: f64 = 0.57;

/// How a number on the scale is sized: a share of the width, because the column
/// it has to fit in is the only thing that constrains how big it may be set.
const LABEL_OF_WIDTH: f64 = 0.19;
const LABEL_MIN: f64 = 6.5;
const LABEL_MAX: f64 = 18.0;

/// How thick a mark is drawn, as a share of the height, and the floor that keeps
/// one visible on a short fader.
const MAJOR_THICKNESS: f64 = 0.008;
const MINOR_THICKNESS: f64 = 0.005;
const THICKNESS_MIN: f64 = 1.0;

/// How finely the drawing follows the box, per length it is built from.
const THUMB_STEP: f64 = 2.0;
const LABEL_STEP: f64 = 1.0;
const THICKNESS_STEP: f64 = 0.5;

/// The numbers a fader's scale carries, and how readily each is given up as
/// there is less room for them.
const LADDER: &[(f32, &str, u8)] = &[
    (0.0, "0", 0),
    (10.0, "10", 1),
    (f32::NEG_INFINITY, "-∞", 1),
    (-10.0, "-10", 2),
    (-20.0, "-20", 2),
    (-30.0, "-30", 2),
    (-40.0, "-40", 2),
    (-50.0, "-50", 2),
    (-60.0, "-60", 2),
    (5.0, "5", 3),
    (-5.0, "-5", 3),
];

/// The unnumbered marks between them: a stretch of the scale and the step it is
/// divided by, finest over the region a fader is actually ridden in.
const MINORS: &[(f32, f32, f32)] = &[
    (-10.0, 10.0, 1.0),
    (-30.0, -10.0, 2.0),
    (-60.0, -30.0, 2.5),
    // **Twelve, so the marks land on round numbers.** The step is walked *up*
    // from the floor, so a stretch whose span is not a whole number of steps
    // puts every mark in it at an odd figure: at ten, -144 marks -134, -124 and
    // so on down the bottom of every fader on the desk. Eighty-four decibels is
    // seven twelves exactly, and twelve is two bits a mark — which is the same
    // thing the floor itself is measured in. See `api::fader::FADER_SILENCE_DB`.
    (api::fader::FADER_SILENCE_DB, -60.0, 12.0),
];

/// The rank every unnumbered mark carries: last to be drawn, first to go.
const MINOR_RANK: u8 = 4;

/// What a fader's travel means, which decides what its scale is marked in.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scale {
    #[default]
    Plain,
    Fader,
}

/// One mark of the scale.
struct Mark {
    at: f64,
    label: Option<&'static str>,
    major: bool,
    rank: u8,
}

impl Scale {
    /// Every mark this scale could carry, before any of them are given up.
    fn marks(self, min: i32, max: i32, detent: i32) -> Vec<Mark> {
        // A decibel ladder is a fact about *this* travel, so a control that is
        // not on it gets the marks that are true of any travel. Nothing offers
        // that combination today; it is here because a scale that quietly
        // mislabels is worse than one that says less.
        let scale = match self {
            Scale::Fader if min == 0 && max == gain::FADER_MAX as i32 => Scale::Fader,
            _ => Scale::Plain,
        };

        match scale {
            Scale::Fader => {
                let mut marks = Vec::with_capacity(LADDER.len() + 32);

                for &(db, label, rank) in LADDER {
                    marks.push(Mark {
                        at: at_db(db),
                        label: Some(label),
                        major: true,
                        rank,
                    });
                }

                for &(from, to, step) in MINORS {
                    let count = ((to - from) / step).round() as i32;

                    // The ends of each stretch are somebody else's mark: they are
                    // the numbered ones this one runs between.
                    for n in 1..count {
                        marks.push(Mark {
                            at: at_db(from + step * n as f32),
                            label: None,
                            major: false,
                            rank: MINOR_RANK,
                        });
                    }
                }

                marks
            }
            Scale::Plain => {
                let span = f64::from(max - min);

                let mut marks = vec![
                    Mark {
                        at: 0.0,
                        label: None,
                        major: true,
                        rank: 1,
                    },
                    Mark {
                        at: 1.0,
                        label: None,
                        major: true,
                        rank: 1,
                    },
                ];

                // The detent goes in first and is never given up: on a control
                // with no unit it is the only mark that says anything, and it is
                // what a double-click returns to.
                if span > 0.0 {
                    marks.insert(
                        0,
                        Mark {
                            at: (f64::from(detent - min) / span).clamp(0.0, 1.0),
                            label: None,
                            major: true,
                            rank: 0,
                        },
                    );
                }

                for n in 1..8 {
                    marks.push(Mark {
                        at: f64::from(n) / 8.0,
                        label: None,
                        major: n % 2 == 0,
                        rank: if n % 2 == 0 { 2 } else { MINOR_RANK },
                    });
                }

                marks
            }
        }
    }
}

/// Where a level in decibels stands on a fader's travel.
fn at_db(db: f32) -> f64 {
    let gain = if db.is_infinite() && db.is_sign_negative() {
        0.0
    } else {
        10.0f32.powf(db / 20.0)
    };

    f64::from(gain::from_gain(gain, gain::FADER_STEPS)) / f64::from(gain::FADER_MAX)
}

/// Keep the marks there is room for, in the order the ladder gives them up.
fn thin(marks: &[Mark], travel: f64, gap: f64, labelled: bool) -> Vec<usize> {
    let mut kept: Vec<usize> = Vec::new();

    for rank in 0..=MINOR_RANK {
        for (index, mark) in marks.iter().enumerate() {
            if mark.rank != rank || (labelled && mark.label.is_none()) {
                continue;
            }

            if kept
                .iter()
                .all(|&k| (marks[k].at - mark.at).abs() * travel >= gap)
            {
                kept.push(index);
            }
        }
    }

    kept
}

/// The drawing as the box works out to it, and the whole of what a resize is
/// compared by.
#[derive(Debug, Default, PartialEq)]
struct Drawn {
    thumb: f64,
    label: f64,
    major: f64,
    minor: f64,
    ticks: Vec<usize>,
    labelled: Vec<usize>,
}

impl Drawn {
    /// What a box of this size works out to.
    fn of(marks: &[Mark], width: f64, height: f64) -> Self {
        let travel = height * (1.0 - TRAVEL_INSET * 2.0);

        // How big a number can be set here, which is what the column it stands
        // in will hold. Below the floor it is a smudge rather than a number, and
        // a fader that narrow has no room for a scale at all.
        let label = step((width * LABEL_OF_WIDTH).min(LABEL_MAX), LABEL_STEP);

        Self {
            thumb: step(
                (width * THUMB_OF_WIDTH)
                    .min(height * THUMB_OF_HEIGHT)
                    .max(THUMB_MIN),
                THUMB_STEP,
            ),
            label,
            major: step(
                (height * MAJOR_THICKNESS).max(THICKNESS_MIN),
                THICKNESS_STEP,
            ),
            minor: step(
                (height * MINOR_THICKNESS).max(THICKNESS_MIN),
                THICKNESS_STEP,
            ),
            ticks: thin(marks, travel, MARK_GAP, false),
            labelled: if label >= LABEL_MIN {
                thin(marks, travel, label * LABEL_GAP, true)
            } else {
                Vec::new()
            },
        }
    }

    /// Whether the *scale* would come out differently — everything except the
    /// thumb, which is drawn from `self` directly.
    fn scale_differs(&self, other: &Self) -> bool {
        self.label != other.label
            || self.major != other.major
            || self.minor != other.minor
            || self.ticks != other.ticks
            || self.labelled != other.labelled
    }
}

/// A length rounded to the step below which two drawings are the same drawing.
fn step(value: f64, step: f64) -> f64 {
    (value / step).round() * step
}

pub(crate) enum Msg {
    Resize(f64, f64),
    Set(i32),
    Grab(i32, i32),
    Drag(i32, i32),
    Release,
    Nudge(i32),
    Reset,
    LearnChanged,
    EditingChanged,
    SetGlobal(Global),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) value: i32,
    pub(crate) min: i32,
    pub(crate) max: i32,
    #[prop_or_default]
    pub(crate) detent: i32,
    #[prop_or_default]
    pub(crate) scale: Scale,
    #[prop_or(Notch::new(5))]
    pub(crate) notch: Notch,
    #[prop_or_default]
    pub(crate) disabled: bool,
    #[prop_or_default]
    pub(crate) address: Option<ControlAddress>,
    #[prop_or_default]
    pub(crate) title: AttrValue,
    #[prop_or_default]
    pub(crate) onchange: Callback<i32>,
    #[prop_or_default]
    pub(crate) class: Classes,
    /// **Laid along the row rather than up it.**
    ///
    /// A fader is a vertical thing and everything about this was written that
    /// way -- the travel is measured from the bottom, the thumb is placed by its
    /// `bottom`, and the scale is a column of numbers. A plugin's parameter is a
    /// *row*, though, and the desk's last controls that were not this component
    /// were rows of `<input type="range">` for exactly that reason.
    ///
    /// What changes is the axis and nothing else: the same travel, the same
    /// notches, the same range strip, the same learning and range-editing modes.
    /// A horizontal fader carries no scale -- the row it stands in has a column
    /// for the reading, and a run of numbers under a parameter would be a second
    /// answer to what the value is.
    #[prop_or_default]
    pub(crate) horizontal: bool,
}

pub(crate) struct Slider {
    /// **Whether this is the control livemix is waiting to learn.**
    ///
    /// Watched here rather than handed down, the way `Block` is handed it: a
    /// fader is drawn by four different components and a `Look` in each of them
    /// would be four places to forget. The listener is per fader and fires only
    /// when something is armed, which is a press rather than a frame.
    learning: bool,
    /// **Whether this fader's *range* is being edited**, in which case the
    /// fader does not move: range editing is a mode and the control under it
    /// goes inert. See `components::range_strip`.
    editing: bool,
    global: Global,
    _global_handle: ContextHandle<Global>,
    _midi_learn: Listener<()>,
    _range_edit: Listener<()>,
    knob: Knob<i32>,
    node: NodeRef,
    size: SizeWatch,
    measured: Option<(f64, f64)>,
    marks: Vec<Mark>,
    drawn: Drawn,
    scale: Html,
    thumb: (f64, f64),
    holding: Option<i32>,
    presses: Presses,
}

/// The handlers, built once in `create` so a render never rebuilds them. Each
/// carries what it is *on* rather than what it would set, which is why none of
/// them closes over a value.
struct Presses {
    down: Callback<PointerEvent>,
    moved: Callback<PointerEvent>,
    up: Callback<PointerEvent>,
    wheel: Callback<WheelEvent>,
    reset: Callback<MouseEvent>,
    key: Callback<KeyboardEvent>,
}

/// How far above the thumb a press still takes the fader.
const GRAB_SLOP: f64 = 4.0;

/// The fader an event landed on.
fn fader_of(event: &PointerEvent) -> Option<Element> {
    let target = event.target()?.dyn_into::<Element>().ok()?;
    target.closest("fader").ok()?
}

/// Where a pointer landed, in this control's own steps, or `None` if the press
/// is not one the fader answers.
fn position(event: &PointerEvent, grabbing: bool) -> Option<i32> {
    let element = fader_of(event)?;
    let rect = element.get_bounding_client_rect();

    // Asked of the element rather than handed down, because this is a free
    // function reached from a listener that has only the event. The attribute is
    // on the fader either way, being what tells a screen reader the same thing.
    let horizontal = element.get_attribute("aria-orientation").as_deref() == Some("horizontal");

    let length = match horizontal {
        true => rect.width(),
        false => rect.height(),
    };

    if length <= 0.0 {
        return None;
    }

    let min = attr_number(&element, "aria-valuemin")?;
    let max = attr_number(&element, "aria-valuemax")?;

    if !grabbing {
        // The press that begins a drag has to be one aimed at the fader. Once
        // one is under way the pointer is captured and may go anywhere.
        //
        // The slop is *before* the thumb along the travel, which is above it on a
        // vertical fader and to the left of it on a horizontal one.
        if let Some(thumb) = element.query_selector("fader-thumb").ok().flatten() {
            let thumb = thumb.get_bounding_client_rect();

            let past = match horizontal {
                true => f64::from(event.client_x()) < thumb.left() - GRAB_SLOP,
                false => f64::from(event.client_y()) < thumb.top() - GRAB_SLOP,
            };

            if past {
                return None;
            }
        }
    }

    // Both axes run from the low end to the high one; they simply disagree about
    // which way that is on screen. A fader's nothing is at the bottom, a row's is
    // at the left.
    let along = match horizontal {
        true => f64::from(event.client_x()) - rect.left(),
        false => rect.bottom() - f64::from(event.client_y()),
    };

    let travel = 1.0 - TRAVEL_INSET * 2.0;
    let at = (along / length - TRAVEL_INSET) / travel;
    let at = at.clamp(0.0, 1.0);

    Some(min + (at * f64::from(max - min)).round() as i32)
}

/// One of the numbers the element carries about its own travel.
fn attr_number(element: &Element, name: &str) -> Option<i32> {
    element.get_attribute(name)?.parse().ok()
}

impl Presses {
    fn new(link: &html::Scope<Slider>, notch: Notch) -> Self {
        Self {
            down: link.batch_callback(move |e: PointerEvent| {
                // Left the way to a right-click, which is how a surface borrows
                // this control: the menu is a document listener that walks up to
                // `data-control`, and a fader that answered every button would
                // move under the press that was asking about it.
                if e.button() != 0 {
                    return None;
                }

                let element = fader_of(&e)?;

                // Whatever the press turns out to mean, it is not a text
                // selection and it is not the start of a drag belonging to
                // anything this stands in.
                e.prevent_default();
                _ = element.dyn_ref::<HtmlElement>().map(HtmlElement::focus);

                // The two positions worth hitting exactly are the detent and the
                // bottom of the travel, and neither is easy to drag onto. A
                // modifier press jumps straight to one: shift for the detent,
                // ctrl for the end. Both take the place of the drag the press
                // would otherwise begin.
                if e.shift_key() {
                    return Some(Msg::Reset);
                }

                if e.ctrl_key() {
                    return Some(Msg::Set(attr_number(&element, "aria-valuemin")?));
                }

                let value = position(&e, false)?;

                // From here the pointer belongs to this fader wherever it goes,
                // which is what lets a drag run off the end of a strip and keep
                // moving the one it started on.
                _ = element.set_pointer_capture(e.pointer_id());

                Some(Msg::Grab(e.pointer_id(), value))
            }),
            moved: link.batch_callback(|e: PointerEvent| {
                // A pointer merely passing over is not a drag, and answering it
                // would cost a fader a measurement per mouse move.
                if e.buttons() == 0 {
                    return None;
                }

                Some(Msg::Drag(e.pointer_id(), position(&e, true)?))
            }),
            up: link.callback(|_: PointerEvent| Msg::Release),
            wheel: link.batch_callback(move |e: WheelEvent| Some(Msg::Nudge(notch.steps(&e)?))),
            reset: link.callback(|_: MouseEvent| Msg::Reset),
            key: link.batch_callback(move |e: KeyboardEvent| {
                let step = match e.key().as_str() {
                    "ArrowUp" | "ArrowRight" => 1,
                    "ArrowDown" | "ArrowLeft" => -1,
                    "PageUp" => notch.coarse(),
                    "PageDown" => -notch.coarse(),
                    "Home" => i32::MIN,
                    "End" => i32::MAX,
                    _ => return None,
                };

                e.prevent_default();
                Some(Msg::Nudge(step))
            }),
        }
    }
}

impl Component for Slider {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let props = ctx.props();
        let link = ctx.link();

        let (global, _global_handle) = link
            .context::<Global>(link.callback(Msg::SetGlobal))
            .expect("missing global");

        let _midi_learn = global.on_midi_learn(link.callback(|()| Msg::LearnChanged));
        let learning = learning(&global, props.address);

        let _range_edit = global.on_midi_range_edit(link.callback(|()| Msg::EditingChanged));
        let editing = editing(&global, props.address);

        Self {
            learning,
            editing,
            global,
            _global_handle,
            _midi_learn,
            _range_edit,
            knob: Knob::new(props.value.clamp(props.min, props.max)),
            node: NodeRef::default(),
            size: SizeWatch::new(),
            measured: None,
            marks: props.scale.marks(props.min, props.max, props.detent),
            drawn: Drawn::default(),
            scale: Html::default(),
            thumb: (0.0, 0.0),
            holding: None,
            presses: Presses::new(ctx.link(), props.notch),
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Props) -> bool {
        let props = ctx.props();

        // Offered rather than assigned: a position of ours coming back is the
        // model catching up, and anything else arriving mid-drag is somewhere
        // the control has already been.
        let mut moved = self.knob.offer(props.value.clamp(props.min, props.max));

        // A fader handed a different address is a different control, so what it
        // says about being learned has to move with it.
        if props.address != old.address {
            self.learning = learning(&self.global, props.address);
            self.editing = editing(&self.global, props.address);
            moved = true;
        }

        if props.scale != old.scale
            || props.min != old.min
            || props.max != old.max
            || props.detent != old.detent
        {
            // A different travel is different marks, so the drawing has to be
            // built again whatever the box works out to — which is what putting
            // it back to nothing says. Comparing what was drawn is only a way of
            // ignoring a *resize*, and this is not one.
            self.marks = props.scale.marks(props.min, props.max, props.detent);
            self.drawn = Drawn::default();
            self.lay_out(props.horizontal);
        }

        moved || props != old
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        let props = ctx.props();

        // **Inert while its own range is being edited.** Editing a range is a
        // mode and the control under it stops competing for the gesture, which
        // is what lets the range take the whole of the control as its target
        // rather than the few pixels of a strip beside it. See
        // `components::range_strip`.
        if self.editing
            && matches!(
                msg,
                Msg::Set(..)
                    | Msg::Grab(..)
                    | Msg::Drag(..)
                    | Msg::Release
                    | Msg::Nudge(..)
                    | Msg::Reset
            )
        {
            return false;
        }

        let value = match msg {
            Msg::SetGlobal(global) => {
                self.global = global;
                return self.reread_learning(ctx);
            }
            Msg::LearnChanged => return self.reread_learning(ctx),
            Msg::EditingChanged => {
                let editing = editing(&self.global, ctx.props().address);

                if self.editing == editing {
                    return false;
                }

                self.editing = editing;
                return true;
            }
            // **A resize is answered only if it would draw something else.**
            // The observer reports every frame a window edge is being dragged,
            // and a mixer has one of these per strip; see [`Drawn`].
            Msg::Resize(width, height) => {
                if self.measured == Some((width, height)) {
                    return false;
                }

                self.measured = Some((width, height));
                return self.lay_out(ctx.props().horizontal);
            }
            Msg::Set(value) => value,
            Msg::Grab(pointer, value) => {
                self.holding = Some(pointer);
                value
            }
            Msg::Drag(pointer, value) => {
                if self.holding != Some(pointer) {
                    return false;
                }

                value
            }
            Msg::Release => {
                self.holding = None;
                return false;
            }
            // From where the control *is*, not from where the model last said it
            // was: the hand is ahead of the round trip for the whole of a drag.
            // Home and End arrive as a whole travel's worth of steps, which
            // saturates and is then clamped to the end it was aimed at — one
            // path rather than two more arms saying the ends by name.
            // **The fader answers for its own range while one is being edited**,
            // rather than moving. It had no guard at all: a wheel over a fader
            // whose range was open moved the fader, which is the control the mode
            // exists to hold still. See `Rotary`, which had the guard and still
            // leaked the event to the page.
            Msg::Nudge(steps) if self.editing => {
                let Some(address) = props.address else {
                    return false;
                };

                let span = (props.min, props.max);

                // **Scaled to the range's notch, not the fader's own.** A step
                // tuned to moving a fader is a sliver of the travel when it is
                // opening and closing a range instead; see
                // `range_strip::range_notch`. Both the wheel and the keys send
                // this message carrying the fader's own step, so the scaling is
                // here rather than said twice at the two senders.
                //
                // Floored at one, so a fader whose step is already the coarser
                // of the two moves by it rather than by nothing.
                let own = props.notch.coarse().max(1);

                let scale = (crate::components::range_strip::range_notch(address, span).coarse()
                    / own)
                    .max(1);

                crate::components::range_strip::resize(
                    &self.global,
                    address,
                    span,
                    steps.saturating_mul(scale),
                );

                return false;
            }
            Msg::Nudge(steps) => self.knob.get().saturating_add(steps),
            Msg::Reset => props.detent,
        };

        if !self.knob.set(value.clamp(props.min, props.max)) {
            return false;
        }

        props.onchange.emit(self.knob.get());
        true
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        self.size
            .watch(&self.node, ctx.link().callback(|(w, h)| Msg::Resize(w, h)));
    }

    fn destroy(&mut self, _: &Context<Self>) {
        self.size.disconnect();
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();
        let presses = &self.presses;

        let span = f64::from(props.max - props.min);
        let at = if span > 0.0 {
            f64::from(self.knob.get() - props.min) / span
        } else {
            0.0
        };

        // The thumb's *centre* stands on the position, through the very
        // function that places the marks — which is what puts the two, and the
        // meters beside them, on one axis; see the module header.
        let (height, width) = self.thumb;
        let bottom = at_travel(at);

        // The corner in pixels rather than in per cent: a percentage radius
        // resolves against each axis on its own, so it is an *ellipse* the
        // moment the box is not square — which is the distortion the drawing
        // was replaced to be rid of. See `THUMB_CORNER`.
        let corner = height * THUMB_CORNER;

        // The two axes swap which measurement is the travel and which is the
        // thickness: a vertical thumb is placed by its `bottom` and is as wide as
        // the fader, a horizontal one by its `left` and as tall as it.
        let thumb = match props.horizontal {
            true => format!(
                "left:{bottom:.3}%;width:{height:.2}px;height:{width:.2}px;\
                 --thumb-corner:{corner:.2}px"
            ),
            false => format!(
                "bottom:{bottom:.3}%;height:{height:.2}px;width:{width:.2}px;\
                 --thumb-corner:{corner:.2}px"
            ),
        };

        html! {
            <fader
                ref={&self.node}
                class={classes!(
                    props.class.clone(),
                    props.horizontal.then_some("horizontal"),
                    self.learning.then_some("learning"),
                )}
                role="slider"
                aria-orientation={match props.horizontal {
                    true => "horizontal",
                    false => "vertical",
                }}
                aria-valuemin={props.min.to_string()}
                aria-valuemax={props.max.to_string()}
                aria-valuenow={self.knob.get().to_string()}
                aria-valuetext={self.reading(ctx)}
                aria-disabled={props.disabled.then_some("true")}
                tabindex={(!props.disabled).then_some("0")}
                title={props.title.clone()}
                data-control={props.address.map(|a| a.to_string())}
                data-learning={self.learning.then(|| "true".to_string())}
                ondblclick={presses.reset.clone()}
                onwheel={presses.wheel.clone()}
                onkeydown={presses.key.clone()}
                onpointerdown={(!props.disabled).then(|| presses.down.clone())}
                onpointermove={presses.moved.clone()}
                onpointerup={presses.up.clone()}
                onpointercancel={presses.up.clone()}
            >
                // No scale along a row: the row has a column for the reading,
                // and a run of numbers under a parameter would be a second answer
                // to what its value is. See `Props::horizontal`.
                if !props.horizontal {
                    {self.scale.clone()}
                }
                <fader-thumb style={thumb}></fader-thumb>
                if let Some(address) = props.address {
                    <RangeStrip
                        {address}
                        min={props.min}
                        max={props.max}
                        vertical={!props.horizontal} />
                }
            </fader>
        }
    }
}

impl Slider {
    /// Re-read whether this is the control being learned, reporting whether the
    /// answer moved.
    fn reread_learning(&mut self, ctx: &Context<Self>) -> bool {
        let learning = learning(&self.global, ctx.props().address);

        if self.learning == learning {
            return false;
        }

        self.learning = learning;
        true
    }

    /// What the position says out loud, for anything reading the control rather
    /// than looking at it. A thousand steps of travel is not an answer.
    fn reading(&self, ctx: &Context<Self>) -> Option<AttrValue> {
        match ctx.props().scale {
            Scale::Fader => {
                let gain = gain::to_gain(self.knob.get().max(0) as u32, gain::FADER_STEPS);
                Some(AttrValue::from(format!("{} dB", gain::to_db(gain))))
            }
            Scale::Plain => None,
        }
    }

    /// Work out what the box this is in draws, and report whether it differs
    /// from what is already drawn.
    fn lay_out(&mut self, horizontal: bool) -> bool {
        let Some((width, height)) = self.measured else {
            return false;
        };

        // **The two axes swap what they mean, so the box is handed over
        // swapped.** Everything below is written for a fader -- the travel is the
        // height, the thumb's thickness comes off the width and is capped by the
        // travel -- and a horizontal one is that turned a quarter turn, not a
        // different drawing. Turning the box here keeps it one piece of
        // arithmetic rather than two that have to agree.
        let (width, height) = match horizontal {
            true => (height, width),
            false => (width, height),
        };

        let drawn = Drawn::of(&self.marks, width, height);

        if self.drawn == drawn {
            return false;
        }

        if self.drawn.scale_differs(&drawn) {
            self.scale = scale_of(&self.marks, &drawn, width, height);
        }

        self.thumb = (drawn.thumb, drawn.thumb * THUMB_RATIO);
        self.drawn = drawn;
        true
    }
}

/// The marks and the numbers, as the elements they are drawn as.
fn scale_of(marks: &[Mark], drawn: &Drawn, width: f64, height: f64) -> Html {
    let mut html = Vec::with_capacity(drawn.labelled.len() + 1);

    let mut major = String::new();
    let mut minor = String::new();

    for &index in &drawn.ticks {
        let mark = &marks[index];

        // Down the box, where the marks are placed up it: the viewport's origin
        // is its top corner and a fader's travel is read from the bottom.
        let y = height * (1.0 - at_travel(mark.at) / 100.0);

        let (length, into) = if mark.major {
            (MAJOR_LENGTH, &mut major)
        } else {
            (MINOR_LENGTH, &mut minor)
        };

        let inset = (1.0 - length) * 0.5 * width;

        _ = write!(
            into,
            "M{inset:.2} {y:.2}h{:.2}",
            (width - inset * 2.0).max(0.0)
        );
    }

    // Stretched to the box rather than fitted to it, so one drawing serves every
    // size between two rebuilds; see above.
    html.push(html! {
        <svg
            class="fader-ticks"
            viewBox={format!("0 0 {width:.2} {height:.2}")}
            preserveAspectRatio="none"
            aria-hidden="true"
        >
            <path class="fader-tick" d={major} style={format!("stroke-width:{:.2}", drawn.major)} />
            <path class="fader-tick" d={minor} style={format!("stroke-width:{:.2}", drawn.minor)} />
        </svg>
    });

    for &index in &drawn.labelled {
        let mark = &marks[index];

        let Some(label) = mark.label else {
            continue;
        };

        let bottom = at_travel(mark.at);
        let size = drawn.label;

        let mut style = String::new();
        _ = write!(
            style,
            "bottom:{bottom:.3}%;font-size:{size:.2}px;width:{:.2}%",
            LABEL_COLUMN * 100.0
        );

        html.push(html! { <fader-label {style}>{label}</fader-label> });
    }

    html.into_iter().collect()
}

/// A share of the travel, as the percentage up the box anything standing on it
/// is placed at. The one place the inset is applied.
fn at_travel(at: f64) -> f64 {
    (TRAVEL_INSET + at * (1.0 - TRAVEL_INSET * 2.0)) * 100.0
}

#[cfg(test)]
mod tests {
    use super::{Drawn, MINOR_RANK, Scale, at_db};
    use crate::gain;

    /// A strip's fader, which is the size all of these are said against.
    const STRIP: (f64, f64) = (44.0, 400.0);

    fn marks() -> Vec<super::Mark> {
        Scale::Fader.marks(0, gain::FADER_MAX as i32, gain::UNARY as i32)
    }

    /// How much of a drag has to cost nothing.
    const AT_MOST: usize = 4;

    /// Count the drawings a drag across `from..to` in whole pixels works out to.
    fn drags(marks: &[super::Mark], from: usize, to: usize, vertical: bool) -> (usize, usize) {
        let mut seen: Vec<Drawn> = Vec::new();
        let mut rebuilds = 0;

        for n in from..to {
            let n = n as f64;

            let drawn = if vertical {
                Drawn::of(marks, STRIP.0, n)
            } else {
                Drawn::of(marks, n, STRIP.1)
            };

            match seen.last() {
                Some(last) if *last == drawn => continue,
                Some(last) if last.scale_differs(&drawn) => rebuilds += 1,
                _ => {}
            }

            seen.push(drawn);
        }

        (seen.len(), rebuilds)
    }

    /// **Most of a drag draws nothing new**, in either axis.
    #[test]
    fn a_drag_is_answered_a_handful_of_times_and_not_every_frame() {
        let marks = marks();

        for (axis, vertical, from, to) in [("height", true, 120, 900), ("width", false, 20, 200)] {
            let steps = to - from;
            let (drawings, _) = drags(&marks, from, to, vertical);

            assert!(
                drawings * AT_MOST <= steps,
                "a {axis} drag of {steps} pixels drew {drawings} times"
            );
        }
    }

    /// **A thumb that moved leaves the scale alone.** The thumb is one inline
    /// style and the scale is fifty elements, so the two are compared
    /// separately — rebuilding the ladder to move a thumb is the expensive half
    /// of the same mistake.
    #[test]
    fn a_scale_is_rebuilt_less_often_than_the_drawing_changes() {
        let marks = marks();
        let (drawings, rebuilds) = drags(&marks, 120, 900, true);

        assert!(
            rebuilds < drawings,
            "every one of the {drawings} drawings a height drag worked out to rebuilt the scale"
        );
    }

    /// And the converse of all of it, or comparing drawings would be a way of
    /// never redrawing at all: a box that has really changed draws something
    /// else.
    #[test]
    fn a_box_that_has_really_changed_draws_something_else() {
        let marks = marks();
        let (width, height) = STRIP;

        assert_ne!(
            Drawn::of(&marks, width, height),
            Drawn::of(&marks, width, height / 2.0)
        );
    }

    /// **A squeezed fader loses marks, never unity.** `thin` works by rank so
    /// that what goes is whatever is worth least, rather than whatever happens
    /// to fall beside a mark already kept.
    #[test]
    fn a_squeezed_scale_gives_up_its_marks_before_it_gives_up_unity() {
        let marks = marks();
        let unity = marks
            .iter()
            .position(|m| m.rank == 0)
            .expect("unity is the mark ranked first");

        let tall = Drawn::of(&marks, STRIP.0, STRIP.1);
        let short = Drawn::of(&marks, STRIP.0, 90.0);

        assert!(short.ticks.len() < tall.ticks.len());
        assert!(short.ticks.contains(&unity), "unity went first");
        assert!(short.labelled.contains(&unity), "unity lost its number");
    }

    /// The ladder is laid out from the taper rather than drawn against it, so
    /// the two cannot drift; these are the three positions anything reading a
    /// fader has an opinion about.
    #[test]
    fn the_scale_stands_where_the_taper_puts_it() {
        assert_eq!(at_db(f32::NEG_INFINITY), 0.0);
        assert_eq!(
            at_db(0.0),
            f64::from(gain::UNARY) / f64::from(gain::FADER_MAX)
        );
        assert_eq!(at_db(10.0), 1.0);
    }

    /// Every mark is placed on the travel and ranked somewhere the thinning can
    /// reach, or it is one that can never be drawn.
    #[test]
    fn every_mark_stands_on_the_travel() {
        for mark in marks() {
            assert!(
                (0.0..=1.0).contains(&mark.at),
                "{} is off the travel",
                mark.at
            );
            assert!(mark.rank <= MINOR_RANK);
        }
    }
}

/// Whether what livemix is waiting to learn is the control this is drawn for. A
/// fader with no address is never it, there being nothing to compare.
fn learning(global: &Global, address: Option<ControlAddress>) -> bool {
    address.is_some() && *global.midi_learn().borrow() == address
}

/// Whether this control's range is the one open for editing, in which case the
/// control itself does not take a gesture; see `components::range_strip`.
fn editing(global: &Global, address: Option<ControlAddress>) -> bool {
    address.is_some() && *global.midi_range_edit().borrow() == address
}
