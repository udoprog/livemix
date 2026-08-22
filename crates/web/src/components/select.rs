//! One button showing the answer, with the rest behind it.
//!
//! **A form row answers with the answer, not with every answer there is.** A run
//! of buttons is a column of which all but one are always wrong, standing
//! permanently in a form whose other rows are one control each, and it grows the
//! form to the width of the longest name whether or not anybody is choosing
//! between them. The strip settled this for tap points already — its tap is one
//! button wearing the glyph for the point it reads, and the four are behind it —
//! and this is that shape said once, for every closed set of answers rather than
//! for that one.
//!
//! [`crate::components::TapSelect`] is this with the four points filled in; the
//! settings pages are this with whatever the setting's answers are. A near-copy
//! is how two of them come to disagree about what a choice looks like.
//!
//! # What it is not
//!
//! Not for a choice of two — that is [`crate::components::Switch`], which says
//! both states on one control and needs no menu to change between them. Not for
//! an open set either: what is behind the button is a list somebody reads, so a
//! hundred answers wants a field to type in, and this wants a handful.

use yew::prelude::*;

use crate::components::ControlAddress;
use crate::ui::ContextMenu;

/// One answer a [`Select`] offers.
///
/// Carried as data rather than asked of a trait, because what an answer is
/// *called* is the caller's business in every case and only sometimes the
/// value's: a tap point names itself, a ballistics rate is a message key
/// resolved against the reader's language, and a headroom is a number with a
/// unit on it that is the same in every language there is.
#[derive(Clone, PartialEq)]
pub(crate) struct Choice<T> {
    pub(crate) value: T,
    pub(crate) label: AttrValue,
    /// A picture of it, for the answers that have one. Drawn beside the label in
    /// the menu, and on the button when this is the answer.
    pub(crate) glyph: Option<Html>,
    /// What this answer is called by something naming *one* of them, as
    /// `data-choice`. A browser test reaching for a particular answer, which it
    /// cannot do by the label without knowing the reader's language.
    pub(crate) key: Option<AttrValue>,
}

impl<T> Choice<T> {
    pub(crate) fn new(value: T, label: impl Into<AttrValue>) -> Self {
        Self {
            value,
            label: label.into(),
            glyph: None,
            key: None,
        }
    }

    /// The same answer, drawn with a picture of itself.
    pub(crate) fn glyph(self, glyph: Html) -> Self {
        Self {
            glyph: Some(glyph),
            ..self
        }
    }

    /// The same answer, answering to a name.
    pub(crate) fn key(self, key: impl Into<AttrValue>) -> Self {
        Self {
            key: Some(key.into()),
            ..self
        }
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props<T: PartialEq + Clone + 'static> {
    /// What is set now. An answer that is none of [`Props::options`] leaves the
    /// button naming nothing, which is a caller that has resolved its sentinel
    /// somewhere other than here; see `TapSelect`, which resolves before it
    /// asks.
    pub(crate) current: T,
    pub(crate) options: Vec<Choice<T>>,
    /// The heading of the menu, which is also what the button is called: it is
    /// the same question asked twice, once as a reading and once as a list.
    pub(crate) prompt: AttrValue,
    /// The sentence explaining the choice, behind the mark in the menu's
    /// heading. Not on the button, for the reason it is not a line of prose in
    /// the menu either; see [`ContextMenu`]'s own `help`.
    #[prop_or_default]
    pub(crate) help: Option<AttrValue>,
    pub(crate) onchange: Callback<T>,
    /// Which control this button *is*, for a surface to borrow and the
    /// right-click menu to find by walking up from what was pressed. `None` on a
    /// form row that is a setting and nothing a hand reaches for mid-mix.
    #[prop_or_default]
    pub(crate) address: Option<ControlAddress>,
    /// What a browser test presses it by. The setting's own key, on the pages
    /// that have one.
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    /// A shape the button takes instead of the form's: see
    /// [`crate::components::TapSelect`], which draws its glyph alone on a
    /// strip's rail where a row is one control wide.
    #[prop_or_default]
    pub(crate) button: Option<Callback<Face, Html>>,
    /// More of the menu, under the answers, for a set that is *nearly* closed: a
    /// field for a value none of them names. See
    /// [`crate::components::NumberSelect`], which is this filled in for a
    /// number.
    ///
    /// Handed the same close choosing a row is wrapped in, so committing what
    /// was typed puts the menu away exactly as picking does — one gesture, one
    /// answer, one menu going down. Drawn by the caller for the reason
    /// [`Props::button`] is: what a typed answer *is* differs every time, where
    /// the list around it does not.
    #[prop_or_default]
    pub(crate) extra: Option<Callback<Callback<()>, Html>>,
}

/// What a caller drawing its own button is handed: everything the ordinary one
/// is drawn from.
#[derive(Clone, PartialEq)]
pub(crate) struct Face {
    /// Whether the menu is up, so a button standing for it can say so.
    pub(crate) open: bool,
    pub(crate) onclick: Callback<MouseEvent>,
    pub(crate) anchor: NodeRef,
}

#[function_component]
pub(crate) fn Select<T>(props: &Props<T>) -> Html
where
    T: PartialEq + Clone + 'static,
{
    let open = use_state(|| false);
    let anchor = use_node_ref();

    let onclick = {
        let open = open.clone();
        Callback::from(move |_: MouseEvent| open.set(true))
    };

    let on_close = {
        let open = open.clone();
        Callback::from(move |()| open.set(false))
    };

    let current = props
        .options
        .iter()
        .find(|choice| choice.value == props.current);

    // Choosing an answer closes the menu behind it: the button that opened it is
    // about to show that answer, so leaving the list up would be the same fact
    // stated twice with nothing left to decide.
    let rows = choices(&props.current, &props.options, {
        let open = open.clone();
        let onchange = props.onchange.clone();

        Callback::from(move |value| {
            open.set(false);
            onchange.emit(value);
        })
    });

    // The shape a form already has for this: the buffer size on the clock page
    // is the same button, showing what is set with the rest behind it. See
    // `.btn.value-select`.
    let button = match &props.button {
        Some(draw) => draw.emit(Face {
            open: *open,
            onclick,
            anchor: anchor.clone(),
        }),
        None => html! {
            <button
                ref={anchor.clone()}
                type="button"
                class="btn value-select fill"
                aria-haspopup="menu"
                aria-expanded={open.to_string()}
                data-control={props.address.map(|a| a.to_token())}
                data-test={props.test.clone()}
                title={props.prompt.clone()}
                {onclick}
            >
                {current.and_then(|choice| choice.glyph.clone())}
                <span class="fill">{current.map(|choice| choice.label.clone())}</span>
                <span class="icon chevron-down" />
            </button>
        },
    };

    html! {
        <>
            {button}

            if *open {
                <ContextMenu
                    // The answer it holds *now*, drawn with the same picture the
                    // button that opened this is wearing and the same one the
                    // row that would change it wears.
                    glyph={current.and_then(|choice| choice.glyph.clone())}
                    prompt={props.prompt.clone()}
                    help={props.help.clone()}
                    {anchor}
                    {on_close}
                >
                    {rows}

                    {props.extra.as_ref().map(|draw| draw.emit({
                        let open = open.clone();
                        Callback::from(move |()| open.set(false))
                    }))}
                </ContextMenu>
            }
        </>
    }
}

/// The list of answers itself, as the run of rows a menu holds.
///
/// **The one place a chooseable row is drawn.** [`Select`] puts it in the menu
/// its own button opens; a caller that places its own menu — a lane's tap point,
/// which opens where the pointer is rather than under a button — calls this
/// instead and gets the same rows. Two drawings of one list is how a tap point
/// in a form and a tap point in a lane's menu come to be two controls.
pub(crate) fn choices<T>(current: &T, options: &[Choice<T>], on_change: Callback<T>) -> Html
where
    T: PartialEq + Clone + 'static,
{
    let row = |choice: &Choice<T>| {
        let active = &choice.value == current;
        let value = choice.value.clone();
        let on_change = on_change.clone();

        html! {
            <button
                type="button"
                class={classes!(
                    "form-toggle",
                    choice.glyph.is_some().then_some("form-toggle-choice"),
                    active.then_some("active"),
                )}
                data-test="select-option"
                data-choice={choice.key.clone()}
                aria-pressed={active.to_string()}
                onclick={move |_: MouseEvent| on_change.emit(value.clone())}
            >
                {choice.glyph.clone()}
                <span>{choice.label.clone()}</span>
            </button>
        }
    };

    html! {
        <div class="segmented-column">{ for options.iter().map(row) }</div>
    }
}
