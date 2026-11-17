//! A line of explanation standing in the page, with the rest of it a hover away.

use yew::prelude::*;

use crate::class;
use crate::ui::Help;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) text: AttrValue,
    #[prop_or_default]
    pub(crate) detail: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) class: Classes,
}

/// **A hint the page states, and the paragraph behind it.**
#[function_component]
pub(crate) fn Note(props: &Props) -> Html {
    html! {
        <span class={classes!(class::FORM_HINT, props.class.clone())} data-test={props.test.clone()}>
            {props.text.clone()}
            if let Some(detail) = &props.detail {
                <Help text={detail.clone()} />
            }
        </span>
    }
}
