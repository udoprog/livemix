//! A number typed rather than chosen.

use core::fmt::Display;
use core::str::FromStr;

use yew::prelude::*;

#[derive(Properties, PartialEq)]
pub(crate) struct Props<T: PartialEq + Clone + 'static> {
    pub(crate) value: Option<T>,
    pub(crate) min: T,
    pub(crate) max: T,
    pub(crate) on_commit: Callback<T>,
    pub(crate) title: AttrValue,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
}

#[function_component]
pub(crate) fn NumberField<T>(props: &Props<T>) -> Html
where
    T: PartialEq + PartialOrd + Clone + Display + FromStr + 'static,
{
    let on_commit = props.on_commit.clone();
    let min = props.min.clone();
    let max = props.max.clone();

    // `onchange` rather than `oninput`: a number is only a number once it is
    // finished, and every keystroke of `16` is a value of one on the way past.
    // Out of range or not a number at all leaves the setting where it was — the
    // field not having changed is the whole of what there is to say about it,
    // and a message under it would be a menu that grows while it is being typed
    // in.
    let commit = Callback::from(move |e: Event| {
        let input: web_sys::HtmlInputElement = e.target_unchecked_into();

        let Ok(value) = input.value().trim().parse::<T>() else {
            return;
        };

        if value < min || value > max {
            return;
        }

        on_commit.emit(value);
    });

    html! {
        <input
            class="input-text"
            type="number"
            min={props.min.to_string()}
            max={props.max.to_string()}
            value={props.value.as_ref().map(T::to_string).unwrap_or_default()}
            data-test={props.test.clone()}
            title={props.title.clone()}
            onchange={commit}
        />
    }
}
