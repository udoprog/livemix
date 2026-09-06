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
//! the right button.** A strip's gain readout snaps the fader back to unity when
//! it is pressed, and that snap has to land under the finger. Nothing at the
//! moment of a press can say whether a second one is coming, so a door on the
//! second press has to hold the first back and hand the snap in late — which is
//! what this component did, and what it cost. The reading carries a menu
//! instead: `menu` names the row that opens the field, and the press goes on
//! meaning what it meant, immediately.
//!
//! **The field asks for one character's width.** A text input is a fifth of a
//! line wide by default, which is what a column sized to fit its readings would
//! then have to hold: opening one would widen the column and take that width off
//! every slider in the panel. It stretches to whatever the readings already
//! needed instead.

use core::marker::PhantomData;

use wasm_bindgen::JsCast;
use web_sys::{EventTarget, HtmlInputElement};
use yew::prelude::*;

use crate::components::PressReadout;
use crate::ui::{ContextMenu, MenuItem};

pub(crate) enum Msg {
    Press,
    Menu(Option<(f64, f64)>),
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
    /// something. Handing it over takes the field off the press and leaves
    /// `menu` as the only door to it; leaving it out keeps the field on the
    /// press, which is what a plugin's reading does.
    #[prop_or_default]
    pub(crate) onpress: Option<Callback<()>>,
    /// The row the reading's own menu offers, worded by the caller because the
    /// caller is what holds the language. Naming it puts a menu behind the right
    /// button; leaving it out means the reading has none.
    #[prop_or_default]
    pub(crate) menu: Option<AttrValue>,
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
    /// Where the reading was right-clicked, which is where its menu stands.
    menu_at: Option<(f64, f64)>,
    marker: PhantomData<T>,
}

impl<T> ValueField<T>
where
    T: PartialEq + Clone + 'static,
{
    /// Open the field on the reading as it stands, putting the menu down.
    fn open(&mut self, ctx: &Context<Self>) -> bool {
        let props = ctx.props();

        let closed = self.menu_at.take().is_some();

        if self.typed.is_some() || props.disabled {
            return closed;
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
            menu_at: None,
            marker: PhantomData,
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, _: &Props<T>) -> bool {
        if ctx.props().disabled {
            self.typed = None;
            self.menu_at = None;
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
                let Some(onpress) = props.onpress.as_ref() else {
                    return self.open(ctx);
                };

                if self.typed.is_some() || props.disabled {
                    return false;
                }

                onpress.emit(());
                false
            }
            Msg::Menu(at) => {
                if self.menu_at == at {
                    return false;
                }

                self.menu_at = at;
                true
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

            let Some(row) = props.menu.clone() else {
                return html! {
                    <PressReadout
                        class={props.class.clone()}
                        test={props.test.clone()}
                        title={props.title.clone()}
                        onclick={link.callback(|_| Msg::Press)}
                    >
                        {props.reading.clone()}
                    </PressReadout>
                };
            };

            let oncontextmenu = link.callback(|e: MouseEvent| {
                e.prevent_default();
                e.stop_propagation();

                Msg::Menu(Some((f64::from(e.client_x()), f64::from(e.client_y()))))
            });
            let onmenukey = link.batch_callback(|event: KeyboardEvent| {
                let reading = event
                    .target()?
                    .dyn_into::<web_sys::Element>()
                    .ok()?
                    .closest("readout")
                    .ok()??;
                let rect = reading.get_bounding_client_rect();
                Some(Msg::Menu(Some((rect.left(), rect.bottom()))))
            });

            let menu = self.menu_at.map(|at| {
                html! {
                    <ContextMenu {at} on_close={link.callback(|()| Msg::Menu(None))}>
                        <menu-group>
                            <MenuItem
                                test="value-field-open"
                                onclick={link.callback(|_: MouseEvent| Msg::Open)}
                            >
                                <icon name="pencil-square" class="menu-glyph" />
                                <span>{row}</span>
                            </MenuItem>
                        </menu-group>
                    </ContextMenu>
                }
            });

            return html! {
                <>
                <PressReadout
                    class={props.class.clone()}
                    test={props.test.clone()}
                    title={props.title.clone()}
                    onclick={link.callback(|_| Msg::Press)}
                    {oncontextmenu}
                    {onmenukey}
                >
                    {props.reading.clone()}
                </PressReadout>

                {menu}
                </>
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
