//! The fader: one control, drawn to whatever box it is given.

use std::fmt::Write;

use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement};
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::{ControlAddress, RangeStrip};
use crate::ctx::link_ctx;
use crate::gain;
use crate::knob::Knob;
use crate::state::Listener;
use crate::ui::SizeWatch;
use crate::wheel::Notch;

/// Where the travel begins and ends, as a share of the box.
const TRAVEL_INSET: f64 = 0.07;

/// How much of the travel the thumb is allowed to take.
const THUMB_OF_HEIGHT: f64 = TRAVEL_INSET * 2.0;

/// How wide the thumb stands against its own height.
const THUMB_RATIO: f64 = 0.5;

/// How much of a narrow box the thumb may fill. A narrow strip keeps the cap's
/// height and gives up only its width, so faders side by side read as one row.
const THUMB_OF_WIDTH: f64 = 0.9;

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
const MARK_GAP: f64 = 9.0;

/// The same for the numbers, as a multiple of the size they are set at.
const LABEL_GAP: f64 = 1.35;

/// The label column, as a share of the width, and the two tick lengths.
const LABEL_COLUMN: f64 = 0.30;
const MAJOR_LENGTH: f64 = 0.32;
const MINOR_LENGTH: f64 = 0.20;

/// How a number on the scale is sized: a share of the width, because the column
/// it has to fit in is the only thing that constrains how big it may be set.
const LABEL_OF_WIDTH: f64 = 0.19;
const LABEL_MIN: f64 = 6.5;
const LABEL_MAX: f64 = 18.0;

/// How thick a mark is drawn, as a share of the height, and the floor that
/// keeps one visible on a short fader.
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
    (12.0, "12", 0),
    (0.0, "0", 0),
    (-12.0, "-12", 0),
    (-24.0, "-24", 0),
    (-36.0, "-36", 0),
    (-48.0, "-48", 0),
    (-72.0, "-72", 0),
    (f32::NEG_INFINITY, "-∞", 0),
];

/// The unnumbered marks between them: a stretch of the scale and the step it is
/// divided by, finest over the region a fader is actually ridden in.
const MINORS: &[(f32, f32, f32)] = &[
    (-12.0, 12.0, 1.0),
    (-48.0, -12.0, 2.0),
    (-72.0, -48.0, 3.0),
    (api::fader::FADER_SILENCE_DB, -72.0, 12.0),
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
    thumb_width: f64,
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

        let label = step((width * LABEL_OF_WIDTH).min(LABEL_MAX), LABEL_STEP);

        let thumb = step((height * THUMB_OF_HEIGHT).max(THUMB_MIN), THUMB_STEP);

        Self {
            thumb,
            thumb_width: step(
                (thumb * THUMB_RATIO)
                    .min(width * THUMB_OF_WIDTH)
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
}

pub(crate) struct Fader {
    learning: bool,
    editing: bool,
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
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

    let length = rect.height();

    if length <= 0.0 {
        return None;
    }

    let min = attr_number(&element, "aria-valuemin")?;
    let max = attr_number(&element, "aria-valuemax")?;

    if !grabbing
        && let Some(thumb) = element.query_selector("fader-thumb").ok().flatten()
        && f64::from(event.client_y()) < thumb.get_bounding_client_rect().top() - GRAB_SLOP
    {
        return None;
    }

    let along = rect.bottom() - f64::from(event.client_y());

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
    fn new(link: &html::Scope<Fader>, notch: Notch) -> Self {
        Self {
            down: link.batch_callback(move |e: PointerEvent| {
                if e.button() != 0 {
                    return None;
                }

                if e.target()
                    .and_then(|t| t.dyn_into::<Element>().ok())
                    .and_then(|t| t.closest("range-strip").ok().flatten())
                    .is_some()
                {
                    return None;
                }

                let element = fader_of(&e)?;

                e.prevent_default();
                _ = element.dyn_ref::<HtmlElement>().map(HtmlElement::focus);

                if e.shift_key() {
                    return Some(Msg::Reset);
                }

                if e.ctrl_key() {
                    return Some(Msg::Set(attr_number(&element, "aria-valuemin")?));
                }

                let value = position(&e, false)?;

                _ = element.set_pointer_capture(e.pointer_id());

                Some(Msg::Grab(e.pointer_id(), value))
            }),
            moved: link.batch_callback(|e: PointerEvent| {
                if e.buttons() == 0 {
                    return None;
                }

                Some(Msg::Drag(e.pointer_id(), position(&e, true)?))
            }),
            up: link.callback(|_: PointerEvent| Msg::Release),
            wheel: link.batch_callback(move |e: WheelEvent| Some(Msg::Nudge(notch.steps(&e)?))),
            reset: link.callback(|_: MouseEvent| Msg::Reset),
            key: link.batch_callback(move |e: KeyboardEvent| {
                let press = key_to(e.key().as_str(), notch)?;

                e.prevent_default();

                Some(match press {
                    Press::Nudge(steps) => Msg::Nudge(steps),
                    Press::Reset => Msg::Reset,
                })
            }),
        }
    }
}

impl Component for Fader {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let props = ctx.props();
        let link = ctx.link();

        let (global, _global_handle) =
            link_ctx::<Self, Global>(link, link.callback(Msg::SetGlobal));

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

        let mut moved = self.knob.offer(props.value.clamp(props.min, props.max));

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
            self.marks = props.scale.marks(props.min, props.max, props.detent);
            self.drawn = Drawn::default();
            self.lay_out();
        }

        moved || props != old
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        let props = ctx.props();

        if !answers(&msg, props.disabled, self.editing) {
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
            Msg::Resize(width, height) => {
                if self.measured == Some((width, height)) {
                    return false;
                }

                self.measured = Some((width, height));
                return self.lay_out();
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
            Msg::Nudge(steps) if self.editing => {
                let Some(address) = props.address else {
                    return false;
                };

                let span = (props.min, props.max);

                let Some(id) = crate::components::range_strip::editing_of(&self.global, address)
                else {
                    return false;
                };

                let own = props.notch.coarse().max(1);

                let scale = (crate::components::range_strip::range_notch(address, span).coarse()
                    / own)
                    .max(1);

                crate::components::range_strip::resize(
                    &self.global,
                    id,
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

        let (height, width) = self.thumb;
        let bottom = at_travel(at);

        let corner = height * THUMB_CORNER;

        let thumb = format!(
            "bottom:{bottom:.3}%;height:{height:.2}px;width:{width:.2}px;\
             --thumb-corner:{corner:.2}px"
        );

        html! {
            <fader
                ref={&self.node}
                class={classes!(
                    props.class.clone(),
                    self.learning.then_some(class::LEARNING),
                )}
                role="slider"
                aria-orientation="vertical"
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
                {self.scale.clone()}
                <fader-thumb style={thumb}></fader-thumb>
                if let Some(address) = props.address {
                    <RangeStrip
                        {address}
                        min={props.min}
                        max={props.max}
                        vertical=true />
                }
            </fader>
        }
    }
}

impl Fader {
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
    fn lay_out(&mut self) -> bool {
        let Some((width, height)) = self.measured else {
            return false;
        };

        let drawn = Drawn::of(&self.marks, width, height);

        if self.drawn == drawn {
            return false;
        }

        if self.drawn.scale_differs(&drawn) {
            self.scale = scale_of(&self.marks, &drawn, width, height);
        }

        self.thumb = (drawn.thumb, drawn.thumb_width);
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

    html.push(html! {
        <svg
            class={class::FADER_TICKS}
            viewBox={format!("0 0 {width:.2} {height:.2}")}
            preserveAspectRatio="none"
            aria-hidden="true"
        >
            <path class={class::FADER_TICK} d={major} style={format!("stroke-width:{:.2}", drawn.major)} />
            <path class={classes!(class::FADER_TICK, class::MINOR)} d={minor} style={format!("stroke-width:{:.2}", drawn.minor)} />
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

/// What a key press asks a fader for. A fader is told how far to move rather
/// than where to stand, so its ends are a move no travel can absorb; the detent
/// is the one place it is sent to, and where that is belongs to the props.
#[derive(Debug, PartialEq, Eq)]
enum Press {
    Nudge(i32),
    Reset,
}

/// Which of those a key press is, or `None` for a key the fader does not answer
/// and leaves to whatever is around it. The arrows move a single step, the page
/// keys a whole notch of the wheel's, and Home and End go to the ends.
///
/// Delete and Backspace go back to the detent, which the double-click was the
/// only way to reach: a fader a hand never touched could not be put back at
/// all. They mean *take this away* everywhere else on the desk -- a note, a
/// band -- and what they take away here is the move that was made.
fn key_to(key: &str, notch: Notch) -> Option<Press> {
    let steps = match key {
        "ArrowUp" | "ArrowRight" => 1,
        "ArrowDown" | "ArrowLeft" => -1,
        "PageUp" => notch.coarse(),
        "PageDown" => -notch.coarse(),
        "Home" => i32::MIN,
        "End" => i32::MAX,
        "Delete" | "Backspace" => return Some(Press::Reset),
        _ => return None,
    };

    Some(Press::Nudge(steps))
}

/// Whether a fader in this state answers a message at all. A fader that is out
/// of play answers nothing that would move it, whichever gesture asked: the
/// handlers are built once and know none of this, so the refusal is here rather
/// than in what is hung on the element, and a missing `tabindex` is then a
/// courtesy to the keyboard rather than the whole of the guard.
///
/// A fader whose range is being edited refuses the same, save the wheel: while
/// the range strip is open the wheel resizes the range instead of moving the
/// fader, so it is not a gesture on the fader to refuse.
fn answers(msg: &Msg, disabled: bool, editing: bool) -> bool {
    match msg {
        Msg::Set(..) | Msg::Grab(..) | Msg::Drag(..) | Msg::Release | Msg::Reset => {
            !disabled && !editing
        }
        Msg::Nudge(..) => editing || !disabled,
        _ => true,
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
    address.is_some_and(|address| {
        crate::components::range_strip::editing_of(global, address).is_some()
    })
}

#[cfg(test)]
mod tests {
    use super::{Drawn, MINOR_RANK, Msg, Press, Scale, answers, at_db, key_to};
    use crate::gain;
    use crate::wheel::Notch;

    /// Every gesture that asks the fader to move, whichever hand made it.
    fn gestures() -> [Msg; 6] {
        [
            Msg::Set(0),
            Msg::Grab(1, 0),
            Msg::Drag(1, 0),
            Msg::Release,
            Msg::Reset,
            Msg::Nudge(1),
        ]
    }

    /// A strip's fader, which is the size all of these are said against.
    const STRIP: (f64, f64) = (44.0, 400.0);

    fn marks() -> Vec<super::Mark> {
        Scale::Fader.marks(0, gain::FADER_MAX as i32, gain::UNARY as i32)
    }

    /// How much of a drag has to cost nothing.
    const AT_MOST: usize = 4;

    /// Count the drawings a drag across `from..to` in whole pixels works out
    /// to.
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
        assert_eq!(at_db(12.0), 1.0);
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

    /// **A fader that is out of play refuses every gesture.** It used to refuse
    /// only the pointer, the wheel and the double-click being left on the
    /// element with nothing but a missing `tabindex` between them and the
    /// value, so a greyed fader still turned under a wheel and still snapped
    /// back to its detent under a double-click.
    #[test]
    fn a_greyed_fader_refuses_every_gesture() {
        for msg in gestures() {
            assert!(!answers(&msg, true, false));
        }
    }

    /// **A live one answers all of them**, which is what says the refusal above
    /// is the greying and not the guard swallowing the control whole.
    #[test]
    fn a_live_fader_answers_every_gesture() {
        for msg in gestures() {
            assert!(answers(&msg, false, false));
        }
    }

    /// **A fader whose range is being edited answers only the wheel**, which is
    /// the gesture that resizes the range rather than one aimed at the fader --
    /// and it answers it greyed too, a range being the strip's to set whether
    /// or not anything is reaching the control it belongs to.
    #[test]
    fn editing_a_range_leaves_the_wheel_to_the_range() {
        for msg in gestures() {
            let wheel = matches!(msg, Msg::Nudge(..));

            assert_eq!(answers(&msg, false, true), wheel);
            assert_eq!(answers(&msg, true, true), wheel);
        }
    }

    /// **A fader has a key back to its detent.** A double-click was the only
    /// way there, so a fader reached by the keyboard could not be put back at
    /// all; Delete and Backspace both do it, which is what they already do to
    /// everything else on the desk that was put there.
    #[test]
    fn a_fader_has_a_key_back_to_its_detent() {
        let notch = Notch::new(5);

        for key in ["Delete", "Backspace"] {
            assert_eq!(key_to(key, notch), Some(Press::Reset), "{key}");
        }
    }

    /// **And answers every key it always did.** The ends are asked for as a
    /// move nothing could absorb rather than as a position, the fader holding
    /// where it stands rather than being told.
    #[test]
    fn a_fader_answers_the_keys_it_always_did() {
        let notch = Notch::new(5);

        for key in ["ArrowUp", "ArrowRight"] {
            assert_eq!(key_to(key, notch), Some(Press::Nudge(1)), "{key}");
        }

        for key in ["ArrowDown", "ArrowLeft"] {
            assert_eq!(key_to(key, notch), Some(Press::Nudge(-1)), "{key}");
        }

        assert_eq!(key_to("PageUp", notch), Some(Press::Nudge(5)));
        assert_eq!(key_to("PageDown", notch), Some(Press::Nudge(-5)));
        assert_eq!(key_to("Home", notch), Some(Press::Nudge(i32::MIN)));
        assert_eq!(key_to("End", notch), Some(Press::Nudge(i32::MAX)));
    }

    /// **A key the fader does not answer is left alone**, which is what lets a
    /// fader standing in a menu be tabbed past and the menu still be dismissed
    /// from on top of it.
    #[test]
    fn a_key_a_fader_does_not_move_on_is_left_where_it_was() {
        let notch = Notch::new(5);

        for key in ["Enter", " ", "Escape", "Tab", "a"] {
            assert_eq!(key_to(key, notch), None, "{key}");
        }
    }

    /// **Nothing the desk tells the fader is refused**, however it is drawn: a
    /// greyed fader still learns that it is being learned, still hears the
    /// box it is in change size, and so is still drawn right when it comes
    /// back into play.
    #[test]
    fn a_greyed_fader_is_still_told_what_it_is() {
        for msg in [
            Msg::LearnChanged,
            Msg::EditingChanged,
            Msg::Resize(1.0, 1.0),
        ] {
            assert!(answers(&msg, true, true));
        }
    }
}
