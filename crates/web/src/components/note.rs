//! A line of explanation standing in the page, with the rest of it a hover away.

use yew::prelude::*;

use crate::ui::Help;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// What is being said, in a line.
    pub(crate) text: AttrValue,
    /// The rest of it, behind the mark. `None` is a note with nothing more to
    /// say, which is most of them.
    #[prop_or_default]
    pub(crate) detail: Option<AttrValue>,
    /// What a browser test finds this by. Left off where the line is furniture
    /// rather than a reading anything asserts on.
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    /// Extra classes for the line: `form-wide` where it stands in a form's grid
    /// and has to cross both columns.
    #[prop_or_default]
    pub(crate) class: Classes,
}

/// **A hint the page states, and the paragraph behind it.**
///
/// The inline `.form-hint` was a `<span>` written out in some thirty places and
/// had nowhere to put a second half, so anything worth explaining was explained
/// *in the page*: the clock settings ran to three hundred and forty-seven
/// characters of prose about a locked Windows engine, above the control it was
/// about, whether or not anybody was in trouble. What a reader wants there is
/// which of the two things happened; the why is what they want once.
///
/// So this is [`crate::components::form::setting`]'s own shape said for a line
/// that has no label to hang a mark off — the line, and a [`Help`] mark after it
/// when there is more. The mark is the same mark, deliberately: a second way of
/// carrying a sentence is a second thing to learn, and a reader who has found
/// one of them has found all of them.
#[function_component]
pub(crate) fn Note(props: &Props) -> Html {
    html! {
        <span class={classes!("form-hint", props.class.clone())} data-test={props.test.clone()}>
            {props.text.clone()}
            if let Some(detail) = &props.detail {
                <Help text={detail.clone()} />
            }
        </span>
    }
}
