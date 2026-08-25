//! A number typed rather than chosen.
//!
//! **The field a nearly-closed set needs**, and the one place its rules are
//! written: what counts as a number, what happens to one out of range, and when
//! a keystroke becomes a setting. It sits under a menu's answers — see
//! [`crate::components::Select`]'s `extra` — because the sets it belongs to are
//! ones where a handful covers what anybody reaches for and the rest is a number
//! with nothing to choose between.
//!
//! Written once because it had grown twice: the grid's count and the clock's
//! buffer size ask the same question with the same three rules, and a near-copy
//! is how two of them come to disagree about whether a blank field means zero.

use core::fmt::Display;
use core::str::FromStr;

use yew::prelude::*;

#[derive(Properties, PartialEq)]
pub(crate) struct Props<T: PartialEq + Clone + 'static> {
    /// What the field shows.
    ///
    /// `None` where the setting is currently not a number at all — the buffer
    /// size's `Auto`, which is an answer above the field rather than a value in
    /// it. The field is then blank, which is the honest reading: there is no
    /// number to show, and showing the one that would be used instead would be
    /// the field claiming an answer nobody gave.
    pub(crate) value: Option<T>,
    /// What a typed answer is held to. **A field with no bounds is a surface a
    /// keystroke can give ten thousand rows.**
    pub(crate) min: T,
    pub(crate) max: T,
    pub(crate) on_commit: Callback<T>,
    /// What the field is for, as its title. The caller's, because the field is
    /// the same control wherever it stands and what is being counted is not.
    pub(crate) title: AttrValue,
    /// What a browser test types into.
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
