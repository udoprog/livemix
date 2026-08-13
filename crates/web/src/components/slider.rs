//! A control that is slid rather than turned.
//!
//! The counterpart to [`crate::components::Rotary`], written to the same
//! contract: it is handed a position in whatever integer steps its caller works
//! in, it owns that position while a hand is on it, and it reports where it has
//! been moved to. Everything about what the number *means* — decibels, a
//! parameter's unit, where unity is — stays with the caller, which is what lets
//! one component serve a gain, a trim and a plugin's threshold alike.
//!
//! Named for the gesture rather than for the job, as `Rotary` is, because a
//! fader is only one of the things drawn this way — and because `Fader` is
//! already the gain, mute and solo a strip carries ([`crate::state::Fader`]),
//! and one word meaning two things in one file is a rename waiting to happen.
//!
//! # Why this is not the strip's fader
//!
//! [`crate::components::Strip`] draws its own `<input type="range">` and will go
//! on doing so. What would be shared is small — the element, [`sync`], a
//! [`Knob`] and four handlers — but what makes lifting it risky is not: the
//! strip's fader also carries the modifier-click snaps to unity and silence, an
//! offset test that suppresses a drag begun far from the thumb, and an
//! imperative push on every render. Every strip in the mixer goes through it,
//! and a regression there reads as a fader that fights the pointer, which is the
//! single hardest bug in this frontend to see and the easiest to cause.
//!
//! So the duplication here is deliberate and small, and unifying the two is its
//! own change with a browser test around it rather than something hidden inside
//! a feature that needed a slider for a different surface.
//!
//! What is *not* duplicated is how the two look. Both wear `.thumb` and both
//! stand in a `<controls>` beside the meters they are read against, and both of
//! those are `style/_controls.scss`'s rather than the mixer's — a fader that came
//! out a plain browser slider on one surface and livemix's own on the other
//! would not be the same fader, which is precisely the claim a control surface
//! makes about it. The behaviour being written twice is a risk taken knowingly;
//! the drawing being written twice would be a bug on sight.

use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::components::ControlAddress;
use crate::knob::Knob;
use crate::wheel::Notch;

pub(crate) enum Msg {
    /// A position the element now holds, from a drag or a keypress.
    Set(i32),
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
    /// Where a double-click returns to.
    #[prop_or_default]
    pub(crate) detent: i32,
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
    presses: Presses,
}

/// The handlers, built once in `create` so a render never rebuilds them. Each
/// carries what it is *on* rather than what it would set, which is why none of
/// them closes over a value.
struct Presses {
    input: Callback<InputEvent>,
    change: Callback<Event>,
    wheel: Callback<WheelEvent>,
    reset: Callback<MouseEvent>,
}

impl Presses {
    fn new(link: &html::Scope<Slider>, notch: Notch) -> Self {
        Self {
            input: link.batch_callback(|e: InputEvent| {
                let input: HtmlInputElement = e.target_unchecked_into();
                let value = str::parse::<i32>(&input.value()).ok()?;
                e.prevent_default();
                Some(Msg::Set(value))
            }),
            change: link.batch_callback(|e: Event| {
                let input: HtmlInputElement = e.target_unchecked_into();
                let value = str::parse::<i32>(&input.value()).ok()?;
                e.prevent_default();
                Some(Msg::Set(value))
            }),
            wheel: link.batch_callback(move |e: WheelEvent| Some(Msg::Nudge(notch.steps(&e)?))),
            reset: link.callback(|_: MouseEvent| Msg::Reset),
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
            presses: Presses::new(ctx.link(), props.notch),
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Props) -> bool {
        let props = ctx.props();

        // Offered rather than assigned: a position of ours coming back is the
        // model catching up, and anything else arriving mid-drag is somewhere
        // the control has already been.
        let moved = self.knob.offer(props.value.clamp(props.min, props.max));

        moved || props != old
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        let props = ctx.props();

        let value = match msg {
            Msg::Set(value) => value,
            // From where the control *is*, not from where the model last said it
            // was: the hand is ahead of the round trip for the whole of a drag.
            Msg::Nudge(steps) => self.knob.get().saturating_add(steps),
            Msg::Reset => props.detent,
        };

        if !self.knob.set(value.clamp(props.min, props.max)) {
            return false;
        }

        props.onchange.emit(self.knob.get());
        true
    }

    #[inline]
    fn rendered(&mut self, _: &Context<Self>, _: bool) {
        sync(&self.node, self.knob.get());
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();
        let presses = &self.presses;

        html! {
            <input
                ref={&self.node}
                class={classes!("thumb", props.class.clone())}
                type="range"
                min={props.min.to_string()}
                max={props.max.to_string()}
                disabled={props.disabled}
                title={props.title.clone()}
                data-control={props.address.map(|a| a.to_token())}
                ondblclick={presses.reset.clone()}
                onwheel={presses.wheel.clone()}
                oninput={presses.input.clone()}
                onchange={presses.change.clone()} />
        }
    }
}

/// Push an owned position into a range element.
///
/// A range input's DOM value does not follow its `value` attribute once the user
/// has touched it, so the position is driven imperatively.
fn sync(node: &NodeRef, value: impl ToString) {
    let Some(input) = node.cast::<HtmlInputElement>() else {
        return;
    };

    let value = value.to_string();

    // Writing a value the element already holds is not free: it moves the thumb,
    // and doing that under a pointer that is dragging it interrupts the drag.
    if input.value() != value {
        input.set_value(&value);
    }
}
