//! A colour, drawn as a colour and nothing else.

use crate::class;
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
            class={class::SWATCH}
            data-test="swatch"
            {style}
            role={props.label.is_some().then_some("img")}
            aria-label={props.label.clone()}
            aria-hidden={props.label.is_none().then_some("true")}
        />
    }
}
