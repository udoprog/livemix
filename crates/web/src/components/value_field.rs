//! A reading typed into.
//!
//! A slider is pointed at, and pointing is as exact as a hand and 1200 steps
//! allow. What it cannot give is *this* number, so the reading beside it opens
//! as a field: press it, type what it already says back in the shape it says it,
//! and the parameter takes it. The caller says what a typed string means, which
//! is how the field stays the inverse of whatever printed the reading.
//!
//! **Enter takes it and Escape puts it back.** Leaving the field takes a reading
//! it can read and puts back one it cannot, so nothing typed correctly is lost
//! by looking away and nothing unreadable is left standing. The mark for one it
//! cannot read is `.invalid`, the same ring every other field in the application
//! wears.
//!
//! **Where the reading's own press already means something, the field moves to
//! the second press.** A strip's gain readout snaps the fader to unity when it
//! is pressed, so the field opens there on a double-click. A double-click fires
//! a single click first, and taking that click at face value would snap the
//! fader to unity on the way to typing a number over it — the number would then
//! be typed over a reading of `0.0` on a fader nobody asked to move. So a caller
//! that hands its press over here has it held back until it is clear no second
//! press is coming; [`SETTLE`] is how long that is, and it is the whole cost of
//! the arrangement.
//!
//! **The field asks for one character's width.** A text input is a fifth of a
//! line wide by default, which is what a column sized to fit its readings would
//! then have to hold: opening one would widen the column and take that width off
//! every slider in the panel. It stretches to whatever the readings already
//! needed instead.

use core::marker::PhantomData;
use core::time::Duration;

use wasm_bindgen::JsCast;
use web_sys::{EventTarget, HtmlInputElement};
use yew::platform::time::sleep;
use yew::prelude::*;

use crate::components::PressReadout;

/// How long a press waits before it counts as a press rather than as the first
/// half of the double-click that opens the field. A desktop calls two presses
/// one double-click for as long as it is configured to, and four tenths of a
/// second is a GTK desktop's default — the widest window this has to cover.
const SETTLE: Duration = Duration::from_millis(400);

pub(crate) enum Msg {
    Press,
    Settled(u32),
    Open,
    Typed(AttrValue),
    Enter(AttrValue),
    Leave(AttrValue),
    Abandon,
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props<T: PartialEq + Clone + 'static> {
    /// What the value reads as while nothing is being typed, which is also what
    /// the field opens holding.
    pub(crate) reading: AttrValue,
    pub(crate) title: AttrValue,
    #[prop_or_default]
    pub(crate) class: Classes,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) disabled: bool,
    /// What a single press on the reading means where it already means
    /// something. Handing it over moves the field's own door to a double-click
    /// and holds the press back for [`SETTLE`]; leaving it out keeps the field
    /// on the first press, which is what a plugin's reading does.
    #[prop_or_default]
    pub(crate) onpress: Option<Callback<()>>,
    pub(crate) parse: Callback<AttrValue, Option<T>>,
    pub(crate) oncommit: Callback<T>,
}

/// **What is typed is held here** rather than read back off the reading, which
/// keeps a repaint from typing over a hand mid-number; see [`NumberField`], which
/// learned it the hard way.
///
/// [`NumberField`]: crate::components::NumberField
pub(crate) struct ValueField<T> {
    typed: Option<AttrValue>,
    field: NodeRef,
    focusing: bool,
    /// Which press is waiting to be taken as one. Anything that takes the wait
    /// away bumps it, so a settle arriving afterwards is stale and does nothing.
    press: u32,
    waiting: bool,
    marker: PhantomData<T>,
}

impl<T> ValueField<T>
where
    T: PartialEq + Clone + 'static,
{
    /// Drop whatever press is waiting, so the settle it scheduled says nothing
    /// when it arrives.
    fn forget_press(&mut self) {
        self.waiting = false;
        self.press = self.press.wrapping_add(1);
    }

    /// Open the field on the reading as it stands.
    fn open(&mut self, ctx: &Context<Self>) -> bool {
        let props = ctx.props();

        self.forget_press();

        if self.typed.is_some() || props.disabled {
            return false;
        }

        self.typed = Some(props.reading.clone());
        self.focusing = true;
        true
    }
}

/// The value an event's field is holding.
fn held(target: Option<EventTarget>) -> AttrValue {
    target
        .and_then(|target| target.dyn_into::<HtmlInputElement>().ok())
        .map(|field| AttrValue::from(field.value()))
        .unwrap_or_default()
}

impl<T> Component for ValueField<T>
where
    T: PartialEq + Clone + 'static,
{
    type Message = Msg;
    type Properties = Props<T>;

    fn create(_: &Context<Self>) -> Self {
        Self {
            typed: None,
            field: NodeRef::default(),
            focusing: false,
            press: 0,
            waiting: false,
            marker: PhantomData,
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, _: &Props<T>) -> bool {
        if ctx.props().disabled {
            self.typed = None;
            self.forget_press();
        }

        true
    }

    fn rendered(&mut self, _: &Context<Self>, _: bool) {
        if !self.focusing {
            return;
        }

        let Some(field) = self.field.cast::<HtmlInputElement>() else {
            return;
        };

        self.focusing = false;
        _ = field.focus();
        field.select();
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        let props = ctx.props();

        match msg {
            Msg::Press => {
                if props.onpress.is_none() {
                    return self.open(ctx);
                }

                if self.typed.is_some() || props.disabled {
                    return false;
                }

                self.press = self.press.wrapping_add(1);
                self.waiting = true;

                let at = self.press;

                ctx.link().send_future(async move {
                    sleep(SETTLE).await;
                    Msg::Settled(at)
                });

                false
            }
            Msg::Settled(at) => {
                if !self.waiting || self.press != at {
                    return false;
                }

                self.waiting = false;

                if let Some(onpress) = props.onpress.as_ref() {
                    onpress.emit(());
                }

                false
            }
            Msg::Open => self.open(ctx),
            Msg::Typed(text) => {
                if self.typed.as_ref() == Some(&text) {
                    return false;
                }

                self.typed = Some(text);
                true
            }
            Msg::Enter(text) => {
                if self.typed.is_none() {
                    return false;
                }

                let Some(value) = props.parse.emit(text.clone()) else {
                    let moved = self.typed.as_ref() != Some(&text);
                    self.typed = Some(text);
                    return moved;
                };

                self.typed = None;
                props.oncommit.emit(value);
                true
            }
            Msg::Leave(text) => {
                if self.typed.take().is_none() {
                    return false;
                }

                if let Some(value) = props.parse.emit(text) {
                    props.oncommit.emit(value);
                }

                true
            }
            Msg::Abandon => self.typed.take().is_some(),
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();
        let link = ctx.link();

        let Some(typed) = self.typed.clone() else {
            if props.disabled {
                return html! {
                    <span
                        class={props.class.clone()}
                        data-test={props.test.clone()}
                        title={props.title.clone()}
                    >
                        {props.reading.clone()}
                    </span>
                };
            }

            let ondblclick = props.onpress.is_some().then(|| {
                link.callback(|e: MouseEvent| {
                    e.prevent_default();
                    Msg::Open
                })
            });

            return html! {
                <PressReadout
                    class={props.class.clone()}
                    test={props.test.clone()}
                    title={props.title.clone()}
                    onclick={link.callback(|_| Msg::Press)}
                    {ondblclick}
                >
                    {props.reading.clone()}
                </PressReadout>
            };
        };

        let unread = props.parse.emit(typed.clone()).is_none();

        html! {
            <input
                ref={self.field.clone()}
                class={classes!("input-text", "value-field", unread.then_some("invalid"))}
                type="text"
                size="1"
                value={typed}
                data-test={props.test.clone()}
                title={props.title.clone()}
                aria-invalid={unread.then_some("true")}
                autocomplete="off"
                oninput={link.callback(|e: InputEvent| Msg::Typed(held(e.target())))}
                onblur={link.callback(|e: FocusEvent| Msg::Leave(held(e.target())))}
                onkeydown={link.batch_callback(|e: KeyboardEvent| match e.key().as_str() {
                    "Enter" => {
                        e.prevent_default();
                        Some(Msg::Enter(held(e.target())))
                    }
                    "Escape" => {
                        e.prevent_default();
                        e.stop_propagation();
                        Some(Msg::Abandon)
                    }
                    _ => None,
                })}
                ondblclick={Callback::from(|e: MouseEvent| e.stop_propagation())}
            />
        }
    }
}
