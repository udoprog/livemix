//! A colour, drawn as a colour and nothing else.
//!
//! What a thing nobody has coloured is drawn in is [`api::Style::seeded`], which
//! is the desk's one answer for every entity that has a colour.

use api::Color;
use yew::prelude::*;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) color: Color,
    #[prop_or_default]
    pub(crate) label: Option<AttrValue>,
}

/// **The dot that tells two things with the same name apart.**
#[function_component]
pub(crate) fn Swatch(props: &Props) -> Html {
    let style = format!("--port-color: {};", props.color);

    html! {
        <span
            class="swatch"
            data-test="swatch"
            {style}
            role={props.label.is_some().then_some("img")}
            aria-label={props.label.clone()}
            aria-hidden={props.label.is_none().then_some("true")}
        />
    }
}
