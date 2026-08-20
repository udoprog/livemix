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

use crate::components::ControlAddress;
use crate::gain;
use crate::knob::Knob;
use crate::ui::SizeWatch;
use crate::wheel::Notch;

/// Where the travel begins and ends, as a share of the box.
///
/// **Restated as `$fader-inset` in `style/_variables.scss`**, which is what
/// insets the meters standing beside a fader. A fader is read by how far up its
/// own meter the bar is, so the two are one axis and the two numbers are one
/// decision: they must change together.
const TRAVEL_INSET: f64 = 0.07;

/// How much of the travel the thumb is allowed to take.
///
/// Twice the inset, so a thumb centred on either end of the travel exactly fills
/// the room reserved for it and never leaves the box.
const THUMB_OF_HEIGHT: f64 = TRAVEL_INSET * 2.0;

/// And how tall it stands against the width it is drawn at, which is what it
/// does everywhere there is room: at the mixer's own proportions the two answers
/// meet, which is where the numbers come from.
const THUMB_OF_WIDTH: f64 = 1.08;

/// The artwork is twice as tall as it is wide, so one number sizes it.
const THUMB_RATIO: f64 = 0.5;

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
///
/// The numbers are set against the left edge and the marks are centred, so the
/// two overlap a little at the narrow end — which is what the drawing this
/// replaces did, at every size, and is why a strip's fader can carry a scale at
/// all in sixty-four pixels.
const LABEL_COLUMN: f64 = 0.28;
const MAJOR_LENGTH: f64 = 0.43;
const MINOR_LENGTH: f64 = 0.57;

/// How a number on the scale is sized: a share of the width, because the column
/// it has to fit in is the only thing that constrains how big it may be set.
///
/// **How many there is room for is not asked here.** That is the height's
/// question and [`thin`] already answers it, by rank, so a fader too short for
/// eleven numbers keeps unity and the ends rather than losing all of them to a
/// size test. Sizing off the height as well was that second test, and it took
/// the scale's numbers off a strip's fader the moment the panel was squeezed.
const LABEL_OF_WIDTH: f64 = 0.19;
const LABEL_MIN: f64 = 6.5;
const LABEL_MAX: f64 = 18.0;

/// How thick a mark is drawn, as a share of the height, and the floor that keeps
/// one visible on a short fader.
const MAJOR_THICKNESS: f64 = 0.008;
const MINOR_THICKNESS: f64 = 0.005;
const THICKNESS_MIN: f64 = 1.0;

/// The numbers a fader's scale carries, and how readily each is given up as
/// there is less room for them.
///
/// Unity first, because it is the one position on a fader that means something
/// on its own; then the two ends, because a scale stopping short of its own
/// travel reads as a fader with more room than it has; then the tens, then the
/// fives. Silence is `-inf`, which [`api::fader::from_gain`] answers with the
/// bottom of the travel — the same door every other mark comes through, rather
/// than a case of its own.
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
const MINORS: &[(f32, f32, f32)] = &[(-10.0, 10.0, 1.0), (-30.0, -10.0, 2.0), (-60.0, -30.0, 2.5)];

/// Below −60 dB there are no decibels left to step in — the last stretch of the
/// travel runs to silence — so its marks are placed along the travel instead,
/// which is what the eye is reading them as down there anyway.
const SILENCE_MARKS: u32 = 3;

/// The rank every unnumbered mark carries: last to be drawn, first to go.
const MINOR_RANK: u8 = 4;

/// What a fader's travel means, which decides what its scale is marked in.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scale {
    /// A position with no unit of its own: a plugin's parameter, whose travel is
    /// whatever its descriptor says. Marked at its ends, its detent and the
    /// quarters between, because those are the only points such a control has.
    #[default]
    Plain,
    /// A strip's gain, marked in decibels off [`api::fader::FADER_STEPS`].
    Fader,
}

/// One mark of the scale.
struct Mark {
    /// Where it stands, as a share of the travel.
    at: f64,
    /// What it is called, for the marks that carry a number.
    label: Option<&'static str>,
    /// Drawn short and thick rather than long and thin.
    major: bool,
    /// How readily it is given up as the fader gets shorter; lower goes last.
    rank: u8,
}

impl Scale {
    /// Every mark this scale could carry, before any of them are given up.
    ///
    /// Built once per layout rather than per render: it is arithmetic over a
    /// table, and a fader renders on every pointer event of a drag.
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

                let floor = at_db(-60.0);

                for n in 1..=SILENCE_MARKS {
                    marks.push(Mark {
                        at: floor * f64::from(n) / f64::from(SILENCE_MARKS + 1),
                        label: None,
                        major: false,
                        rank: MINOR_RANK,
                    });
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
///
/// Greedy by rank rather than along the travel: a scale thinned from one end
/// down loses whichever mark happens to fall next to one already kept, which on
/// a fader is as likely to be unity as it is a tick nobody would miss.
fn thin(marks: &[Mark], travel: f64, gap: f64, labelled: bool) -> Vec<&Mark> {
    let mut kept: Vec<&Mark> = Vec::new();

    for rank in 0..=MINOR_RANK {
        for mark in marks {
            if mark.rank != rank || (labelled && mark.label.is_none()) {
                continue;
            }

            if kept.iter().all(|k| (k.at - mark.at).abs() * travel >= gap) {
                kept.push(mark);
            }
        }
    }

    kept
}

pub(crate) enum Msg {
    /// The box this is drawn in, as the observer measured it.
    Resize(f64, f64),
    /// A position the control now holds, from a press, a drag or a keypress.
    Set(i32),
    /// A press that took the control: the pointer to follow, and where it
    /// landed. Both are resolved in the handler, where the event still knows
    /// which element it was on.
    Grab(i32, i32),
    /// A drag from the pointer that took it. Ignored from any other, which is
    /// what makes a second finger on the same fader harmless.
    Drag(i32, i32),
    /// The hand came off.
    Release,
    /// A movement from wherever the control is, which only this component knows.
    Nudge(i32),
    /// Back to the detent, which is what a double-click means on every control
    /// that has one.
    Reset,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// The position the model holds, in this control's own integer steps.
    pub(crate) value: i32,
    pub(crate) min: i32,
    pub(crate) max: i32,
    /// Where a double-click, and a shift-press, return to.
    #[prop_or_default]
    pub(crate) detent: i32,
    /// What the travel means, which is the whole of what the scale is drawn
    /// from. See [`Scale`].
    #[prop_or_default]
    pub(crate) scale: Scale,
    /// How far one notch of the wheel moves it; shift is the fine pass over the
    /// same travel. See [`Notch`].
    #[prop_or(Notch::new(5))]
    pub(crate) notch: Notch,
    #[prop_or_default]
    pub(crate) disabled: bool,
    /// Which control this is, so a right-click on it can be resolved by the one
    /// delegated handler. See [`crate::components::Block`] for the argument.
    #[prop_or_default]
    pub(crate) address: Option<ControlAddress>,
    #[prop_or_default]
    pub(crate) title: AttrValue,
    /// Fired with the position it has been moved to.
    #[prop_or_default]
    pub(crate) onchange: Callback<i32>,
    #[prop_or_default]
    pub(crate) class: Classes,
}

pub(crate) struct Slider {
    /// The position under the hand. It answers to the pointer first and adopts
    /// the model's position only once that has caught up; see [`Knob`].
    knob: Knob<i32>,
    node: NodeRef,
    size: SizeWatch,
    /// The box the observer last measured, or nothing before the first pass.
    /// Nothing is drawn until there is a size, because every part of the drawing
    /// is a length taken off it.
    measured: Option<(f64, f64)>,
    /// The scale, built when the box or the travel changes and cloned on every
    /// render after that. **`view` is not where things are built**: a drag pays
    /// for this once per pointer event otherwise, and a mixer has one of these
    /// per strip.
    scale: Html,
    /// How the thumb is drawn at this size: its height, its width, both in
    /// pixels.
    thumb: (f64, f64),
    /// The pointer that has hold of it, if any.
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
///
/// **A press above the thumb does nothing, a press on it or below it takes it.**
/// The rule is the range element's own, kept: dragging a fader *down* is the
/// gesture a hand reaches past the thumb for, where a press above one that is
/// low is nearly always a press meant for something else — and answering it
/// slams a channel up, which is the one direction a mistake here is loud in.
const GRAB_SLOP: f64 = 4.0;

/// The fader an event landed on.
///
/// Walked up from the event's *target*, never taken from `currentTarget`: Yew
/// listens once at the root of the application and dispatches to components
/// afterwards, by which time the browser's own dispatch has finished and
/// `currentTarget` is null. The target itself is whichever mark of the scale the
/// pointer happened to be over.
fn fader_of(event: &PointerEvent) -> Option<Element> {
    let target = event.target()?.dyn_into::<Element>().ok()?;
    target.closest("fader").ok()?
}

/// Where a pointer landed, in this control's own steps, or `None` if the press
/// is not one the fader answers.
///
/// Read off the element rather than out of the component, because a handler
/// built once in `create` has no position to close over. The travel and the ends
/// are on the element as the ARIA attributes that say the same thing to anything
/// else reading the control, so there is one place they are written down.
fn position(event: &PointerEvent, grabbing: bool) -> Option<i32> {
    let element = fader_of(event)?;
    let rect = element.get_bounding_client_rect();

    if rect.height() <= 0.0 {
        return None;
    }

    let min = attr_number(&element, "aria-valuemin")?;
    let max = attr_number(&element, "aria-valuemax")?;
    let y = f64::from(event.client_y());

    if !grabbing {
        // The press that begins a drag has to be one aimed at the fader. Once
        // one is under way the pointer is captured and may go anywhere.
        let thumb = element.query_selector("fader-thumb").ok().flatten();

        if let Some(thumb) = thumb
            && y < thumb.get_bounding_client_rect().top() - GRAB_SLOP
        {
            return None;
        }
    }

    let travel = 1.0 - TRAVEL_INSET * 2.0;
    let at = ((rect.bottom() - y) / rect.height() - TRAVEL_INSET) / travel;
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

        Self {
            knob: Knob::new(props.value.clamp(props.min, props.max)),
            node: NodeRef::default(),
            size: SizeWatch::new(),
            measured: None,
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
        let moved = self.knob.offer(props.value.clamp(props.min, props.max));

        if props.scale != old.scale
            || props.min != old.min
            || props.max != old.max
            || props.detent != old.detent
        {
            self.lay_out(ctx);
        }

        moved || props != old
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        let props = ctx.props();

        let value = match msg {
            Msg::Resize(width, height) => {
                if self.measured == Some((width, height)) {
                    return false;
                }

                self.measured = Some((width, height));
                self.lay_out(ctx);
                return true;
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

        let thumb = format!("bottom:{bottom:.3}%;height:{height:.2}px;width:{width:.2}px");

        html! {
            <fader
                ref={&self.node}
                class={props.class.clone()}
                role="slider"
                aria-orientation="vertical"
                aria-valuemin={props.min.to_string()}
                aria-valuemax={props.max.to_string()}
                aria-valuenow={self.knob.get().to_string()}
                aria-valuetext={self.reading(ctx)}
                aria-disabled={props.disabled.then_some("true")}
                tabindex={(!props.disabled).then_some("0")}
                title={props.title.clone()}
                data-control={props.address.map(|a| a.to_token())}
                ondblclick={presses.reset.clone()}
                onwheel={presses.wheel.clone()}
                onkeydown={presses.key.clone()}
                onpointerdown={(!props.disabled).then(|| presses.down.clone())}
                onpointermove={presses.moved.clone()}
                onpointerup={presses.up.clone()}
                onpointercancel={presses.up.clone()}
            >
                {self.scale.clone()}
                <fader-thumb style={thumb}></fader-thumb>
            </fader>
        }
    }
}

impl Slider {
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

    /// Rebuild the drawing for the box this is now in.
    ///
    /// Everything here is a length taken off the measurement, so there is
    /// nothing to draw before the first one arrives — which is also why the
    /// thumb comes out zero-sized until then rather than at some size it would
    /// then jump from.
    fn lay_out(&mut self, ctx: &Context<Self>) {
        let props = ctx.props();

        let Some((width, height)) = self.measured else {
            return;
        };

        let thumb_height = (width * THUMB_OF_WIDTH)
            .min(height * THUMB_OF_HEIGHT)
            .max(THUMB_MIN);

        self.thumb = (thumb_height, thumb_height * THUMB_RATIO);

        let travel = height * (1.0 - TRAVEL_INSET * 2.0);
        let marks = props.scale.marks(props.min, props.max, props.detent);

        // How big a number can be set here, which is what the column it stands
        // in will hold. Below the floor it is a smudge rather than a number, and
        // a fader that narrow has no room for a scale at all.
        let label_size = (width * LABEL_OF_WIDTH).min(LABEL_MAX);

        let ticks = thin(&marks, travel, MARK_GAP, false);

        let labelled = if label_size >= LABEL_MIN {
            thin(&marks, travel, label_size * LABEL_GAP, true)
        } else {
            Vec::new()
        };

        let major = (height * MAJOR_THICKNESS).max(THICKNESS_MIN);
        let minor = (height * MINOR_THICKNESS).max(THICKNESS_MIN);

        let mut html = Vec::with_capacity(ticks.len() + labelled.len());

        for mark in ticks {
            let bottom = at_travel(mark.at);

            let (length, thickness) = if mark.major {
                (MAJOR_LENGTH, major)
            } else {
                (MINOR_LENGTH, minor)
            };

            let mut style = String::new();
            _ = write!(
                style,
                "bottom:{bottom:.3}%;height:{thickness:.2}px;left:{:.2}%;right:{:.2}%",
                (1.0 - length) * 50.0,
                (1.0 - length) * 50.0
            );

            html.push(html! { <fader-mark {style}></fader-mark> });
        }

        for mark in labelled {
            let Some(label) = mark.label else {
                continue;
            };

            let bottom = at_travel(mark.at);

            let mut style = String::new();
            _ = write!(
                style,
                "bottom:{bottom:.3}%;font-size:{label_size:.2}px;width:{:.2}%",
                LABEL_COLUMN * 100.0
            );

            html.push(html! { <fader-label {style}>{label}</fader-label> });
        }

        self.scale = html.into_iter().collect();
    }
}

/// A share of the travel, as the percentage up the box anything standing on it
/// is placed at. The one place the inset is applied.
fn at_travel(at: f64) -> f64 {
    (TRAVEL_INSET + at * (1.0 - TRAVEL_INSET * 2.0)) * 100.0
}
