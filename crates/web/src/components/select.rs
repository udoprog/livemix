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
#[derive(Clone, PartialEq)]
pub(crate) struct Choice<T> {
    pub(crate) value: T,
    pub(crate) label: AttrValue,
    pub(crate) glyph: Option<Html>,
    pub(crate) key: Option<AttrValue>,
    pub(crate) hint: Option<AttrValue>,
    /// **Whether this answer is happening right now.**
    ///
    /// Not whether it is *chosen* -- that is `current` -- but whether the thing
    /// it names is doing something as the menu is being read. A note being held
    /// on a controller, in the list a note is picked from: the point is to find
    /// your answer by making it happen rather than by knowing its name.
    pub(crate) live: bool,
}

impl<T> Choice<T> {
    pub(crate) fn new(value: T, label: impl Into<AttrValue>) -> Self {
        Self {
            value,
            label: label.into(),
            glyph: None,
            key: None,
            hint: None,
            live: false,
        }
    }

    /// Mark this answer as one that is happening now; see [`Choice::live`].
    pub(crate) fn live(mut self) -> Self {
        self.live = true;
        self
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

    /// The same answer, saying what it does.
    pub(crate) fn hint(self, hint: impl Into<AttrValue>) -> Self {
        Self {
            hint: Some(hint.into()),
            ..self
        }
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props<T: PartialEq + Clone + 'static> {
    pub(crate) current: T,
    pub(crate) options: Vec<Choice<T>>,
    pub(crate) prompt: AttrValue,
    #[prop_or_default]
    pub(crate) help: Option<AttrValue>,
    pub(crate) onchange: Callback<T>,
    #[prop_or_default]
    pub(crate) address: Option<ControlAddress>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) button: Option<Callback<Face, Html>>,
    #[prop_or_default]
    pub(crate) extra: Option<Callback<Callback<()>, Html>>,
}

/// What a caller drawing its own button is handed: everything the ordinary one
/// is drawn from.
#[derive(Clone, PartialEq)]
pub(crate) struct Face {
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
                data-control={props.address.map(|a| a.to_string())}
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
pub(crate) fn include_current<T>(
    options: &mut Vec<Choice<T>>,
    current: T,
    label: impl Into<AttrValue>,
    key: impl Into<AttrValue>,
) where
    T: Ord + Clone,
{
    if options.iter().any(|choice| choice.value == current) {
        return;
    }

    let at = options.partition_point(|choice| choice.value < current);
    options.insert(at, Choice::new(current, label).key(key));
}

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
                    // **Happening now**, which is a different fact from being
                    // chosen and wears a different mark; see `Choice::live`.
                    choice.live.then_some("live"),
                )}
                data-test="select-option"
                data-choice={choice.key.clone()}
                data-live={choice.live.then(|| "true".to_string())}
                title={choice.hint.clone()}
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

#[cfg(test)]
mod tests {
    use super::{Choice, include_current};

    fn sizes(values: &[u32]) -> Vec<Choice<u32>> {
        values
            .iter()
            .map(|&value| Choice::new(value, value.to_string()))
            .collect()
    }

    /// **A typed answer goes on the list, in the place a reader would look for
    /// it.** The button names its answer by looking it up, so this is what stands
    /// between a typed value and a control that has apparently forgotten its
    /// setting.
    #[test]
    fn an_answer_that_is_not_offered_is_added_in_order() {
        let mut options = sizes(&[16, 128, 256, 512]);
        include_current(&mut options, 300, "300", "300");

        let values = options.iter().map(|c| c.value).collect::<Vec<_>>();
        assert_eq!(values, [16, 128, 256, 300, 512]);
    }

    /// And one that *is* offered is left exactly where it was, rather than drawn
    /// twice.
    #[test]
    fn an_answer_already_on_the_list_is_not_added_again() {
        let mut options = sizes(&[16, 128, 256]);
        include_current(&mut options, 128, "128", "128");

        let values = options.iter().map(|c| c.value).collect::<Vec<_>>();
        assert_eq!(values, [16, 128, 256]);
    }

    /// The ends, which is where an off-by-one in the insertion point would show.
    #[test]
    fn an_answer_past_either_end_lands_at_that_end() {
        let mut options = sizes(&[16, 128]);
        include_current(&mut options, 8, "8", "8");
        include_current(&mut options, 8192, "8192", "8192");

        let values = options.iter().map(|c| c.value).collect::<Vec<_>>();
        assert_eq!(values, [8, 16, 128, 8192]);
    }

    /// **`None` sorts first**, which is what puts a rate of `Auto` above every
    /// number rather than between two of them. The clock page relies on it: Auto
    /// is drawn as the first answer and a typed rate has to land below it.
    #[test]
    fn nothing_chosen_sorts_above_every_choice() {
        let mut options = vec![
            Choice::new(None, "auto"),
            Choice::new(Some(44_100), "44100"),
            Choice::new(Some(48_000), "48000"),
        ];

        include_current(&mut options, Some(37_800), "37800", "37800");

        let values = options.iter().map(|c| c.value).collect::<Vec<_>>();
        assert_eq!(values, [None, Some(37_800), Some(44_100), Some(48_000)]);
    }
}
