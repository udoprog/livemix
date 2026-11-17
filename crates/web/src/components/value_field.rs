use core::marker::PhantomData;

use wasm_bindgen::JsCast;
use web_sys::{EventTarget, HtmlInputElement};
use yew::prelude::*;

use crate::class;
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
    /// The class of the field while a value is being typed into it.
    #[prop_or_default]
    pub(crate) field_class: Classes,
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

/// Editable parameter readout whose caller parses the displayed format. Enter
/// commits, Escape restores, and blur commits valid input or restores invalid
/// input. Invalid text uses the shared `.invalid` indicator.
///
/// When left-click already has an action, `menu` exposes editing on right-click
/// without delaying that action to detect a double-click. The input requests one
/// character of width, then stretches to the existing readout column so editing
/// does not shrink adjacent sliders.
/// Typed state is held separately so repainting cannot overwrite an edit.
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
                        <MenuItem
                            test="value-field-open"
                            onclick={link.callback(|_: MouseEvent| Msg::Open)}
                        >
                            <icon name="pencil-square" class={class::MENU_GLYPH} />
                            <span>{row}</span>
                        </MenuItem>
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
                class={classes!(class::INPUT_TEXT, class::VALUE_FIELD, props.field_class.clone(), unread.then_some(class::INVALID))}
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
