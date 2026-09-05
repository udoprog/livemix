//! The slider: a value taken along one horizontal travel.
//!
//! A fader is ridden by its cap and a slider is pointed at, which is the whole
//! difference between the two and the reason this is not the fader wearing a
//! different box. A press lands the knob where the pointer is, wherever on the
//! travel that is, and the travel behind the knob is drawn so that a row of
//! them reads as a row of readings rather than as scattered thumbs.

use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement};
use yew::prelude::*;

use crate::Global;
use crate::components::{ControlAddress, RangeStrip};
use crate::ctx::link_ctx;
use crate::knob::Knob;
use crate::state::Listener;
use crate::wheel::Notch;

pub(crate) enum Msg {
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
    #[prop_or(Notch::new(5))]
    pub(crate) notch: Notch,
    #[prop_or_default]
    pub(crate) disabled: bool,
    #[prop_or_default]
    pub(crate) address: Option<ControlAddress>,
    #[prop_or_default]
    pub(crate) title: AttrValue,
    /// What the position says out loud, which for a plugin parameter is the
    /// same string the row prints beside it. A count of steps is not an answer.
    #[prop_or_default]
    pub(crate) reading: AttrValue,
    #[prop_or_default]
    pub(crate) onchange: Callback<i32>,
    #[prop_or_default]
    pub(crate) class: Classes,
}

pub(crate) struct Slider {
    learning: bool,
    editing: bool,
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    _midi_learn: Listener<()>,
    _range_edit: Listener<()>,
    knob: Knob<i32>,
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

/// The slider an event landed on.
fn slider_of(event: &PointerEvent) -> Option<Element> {
    let target = event.target()?.dyn_into::<Element>().ok()?;
    target.closest("slider").ok()?
}

/// Where a pointer stands on a slider's travel, in that control's own steps.
///
/// **The travel is the run the knob's centre takes, not the box.** The knob is
/// round and half of it hangs past each end of that run, so measuring against
/// the box would put the ends out of reach and would read every press as
/// standing a little short of where the knob is drawn.
fn position(event: &PointerEvent) -> Option<i32> {
    let element = slider_of(event)?;
    let rect = element.get_bounding_client_rect();

    let knob = element
        .query_selector("slider-knob")
        .ok()
        .flatten()
        .map(|knob| knob.get_bounding_client_rect().width())
        .unwrap_or_default();

    let travel = rect.width() - knob;

    if travel <= 0.0 {
        return None;
    }

    let min = attr_number(&element, "aria-valuemin")?;
    let max = attr_number(&element, "aria-valuemax")?;

    let along = f64::from(event.client_x()) - rect.left() - knob * 0.5;
    let at = (along / travel).clamp(0.0, 1.0);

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

                let element = slider_of(&e)?;

                e.prevent_default();
                _ = element.dyn_ref::<HtmlElement>().map(HtmlElement::focus);

                if e.shift_key() {
                    return Some(Msg::Reset);
                }

                if e.ctrl_key() {
                    return Some(Msg::Set(attr_number(&element, "aria-valuemin")?));
                }

                let value = position(&e)?;

                _ = element.set_pointer_capture(e.pointer_id());

                Some(Msg::Grab(e.pointer_id(), value))
            }),
            moved: link.batch_callback(|e: PointerEvent| {
                if e.buttons() == 0 {
                    return None;
                }

                Some(Msg::Drag(e.pointer_id(), position(&e)?))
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
            holding: None,
            presses: Presses::new(link, props.notch),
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

        moved || props != old
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        let props = ctx.props();

        if self.editing
            && matches!(
                msg,
                Msg::Set(..) | Msg::Grab(..) | Msg::Drag(..) | Msg::Release | Msg::Reset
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
                let editing = editing(&self.global, props.address);

                if self.editing == editing {
                    return false;
                }

                self.editing = editing;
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

    fn view(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();
        let presses = &self.presses;

        let span = f64::from(props.max - props.min);

        let share = |value: i32| match span > 0.0 {
            true => f64::from(value - props.min) / span,
            false => 0.0,
        };

        let at = share(self.knob.get());

        let detent = (props.detent > props.min && props.detent < props.max)
            .then(|| share(props.detent));

        html! {
            <slider
                class={classes!(props.class.clone(), self.learning.then_some("learning"))}
                role="slider"
                aria-orientation="horizontal"
                aria-valuemin={props.min.to_string()}
                aria-valuemax={props.max.to_string()}
                aria-valuenow={self.knob.get().to_string()}
                aria-valuetext={(!props.reading.is_empty()).then(|| props.reading.clone())}
                aria-disabled={props.disabled.then_some("true")}
                tabindex={(!props.disabled).then_some("0")}
                title={props.title.clone()}
                data-control={props.address.map(|a| a.to_string())}
                data-learning={self.learning.then(|| "true".to_string())}
                style={format!("--slider-at:{at:.4}")}
                ondblclick={presses.reset.clone()}
                onwheel={presses.wheel.clone()}
                onkeydown={presses.key.clone()}
                onpointerdown={(!props.disabled).then(|| presses.down.clone())}
                onpointermove={presses.moved.clone()}
                onpointerup={presses.up.clone()}
                onpointercancel={presses.up.clone()}
            >
                <slider-travel></slider-travel>
                if let Some(detent) = detent {
                    <slider-detent style={format!("--slider-detent:{detent:.4}")}></slider-detent>
                }
                <slider-knob></slider-knob>
                if let Some(address) = props.address {
                    <RangeStrip
                        {address}
                        min={props.min}
                        max={props.max}
                        vertical=false />
                }
            </slider>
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
}

/// Whether what livemix is waiting to learn is the control this is drawn for. A
/// slider with no address is never it, there being nothing to compare.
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
