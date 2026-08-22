//! A number picked from a handful, or typed when none of them is the one.
//!
//! [`crate::components::Select`] with the answers filled in as numbers and its
//! menu given a field, because a count is the one kind of setting whose set of
//! answers is *nearly* closed: a handful covers what anybody reaches for, and
//! the one time it does not, the answer is a number and there is nothing to
//! choose between — it is typed.
//!
//! A run of buttons said this before, one per offered number, which is a form
//! row several controls wide of which all but one are always wrong (see
//! `Select`'s own argument) and which has no room at all for a number that is
//! not on it.

use yew::prelude::*;

use crate::components::{Choice, Select};
use crate::l10n::L10n;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// What is set now, offered or typed.
    pub(crate) current: usize,
    /// The numbers on the list, in the order they are read.
    pub(crate) options: Vec<usize>,
    /// What a typed answer is held to. A field with no bounds is a surface a
    /// keystroke can give ten thousand rows.
    pub(crate) min: usize,
    pub(crate) max: usize,
    /// The heading of the menu, which is also what the button is called.
    pub(crate) prompt: AttrValue,
    #[prop_or_default]
    pub(crate) help: Option<AttrValue>,
    pub(crate) onchange: Callback<usize>,
    /// What a browser test presses the button by. The field beside the list
    /// answers to the same name with `-custom` on the end, so a test that knows
    /// one knows the other.
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
}

#[function_component]
pub(crate) fn NumberSelect(props: &Props) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");

    let options = props
        .options
        .iter()
        .map(|&value| Choice::new(value, value.to_string()).key(value.to_string()))
        .collect::<Vec<_>>();

    // The field carries the number whatever it is, offered or not: this is one
    // setting, and a field that emptied itself the moment the answer was on the
    // list would be the same answer said in two places and only sometimes.
    let current = props.current;
    let (min, max) = (props.min, props.max);
    let test = props.test.clone();

    let extra = {
        let onchange = props.onchange.clone();

        Callback::from(move |close: Callback<()>| {
            let onchange = onchange.clone();

            // `onchange` rather than `oninput`: a number is only a number once
            // it is finished, and every keystroke of `16` is a grid of one
            // column on the way past. Out of range or not a number at all
            // leaves the setting where it was — the field not having changed is
            // the whole of what there is to say about it.
            let commit = Callback::from(move |e: Event| {
                let input: web_sys::HtmlInputElement = e.target_unchecked_into();

                let Ok(value) = input.value().trim().parse::<usize>() else {
                    return;
                };

                if !(min..=max).contains(&value) {
                    return;
                }

                close.emit(());
                onchange.emit(value);
            });

            html! {
                <input
                    class="input-text"
                    type="number"
                    min={min.to_string()}
                    max={max.to_string()}
                    value={current.to_string()}
                    data-test={test.clone().map(|test| format!("{test}-custom"))}
                    title={l10n.text("number-custom")}
                    onchange={commit}
                />
            }
        })
    };

    html! {
        <Select<usize>
            current={props.current}
            {options}
            prompt={props.prompt.clone()}
            help={props.help.clone()}
            onchange={props.onchange.clone()}
            test={props.test.clone()}
            {extra}
        />
    }
}
