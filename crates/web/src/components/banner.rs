//! A warning the page states above the fields it is about.

use yew::prelude::*;

use crate::ui::Help;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) text: AttrValue,
    #[prop_or_default]
    pub(crate) detail: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    /// Where the banner stands; `form-wide` for the whole width of a form.
    #[prop_or_default]
    pub(crate) class: Classes,
}

/// **What a page warns about before anything under it makes sense**, and the
/// paragraph behind it. [`Note`]'s louder twin, said the same way and carrying
/// the same parts.
///
/// [`Note`]: crate::components::Note
#[function_component]
pub(crate) fn Banner(props: &Props) -> Html {
    html! {
        <div
            class={classes!("banner", "banner-warning", props.class.clone())}
            data-test={props.test.clone()}
        >
            {props.text.clone()}
            if let Some(detail) = &props.detail {
                <Help text={detail.clone()} />
            }
        </div>
    }
}
