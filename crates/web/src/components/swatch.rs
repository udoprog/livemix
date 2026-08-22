//! A colour, drawn as a colour and nothing else.

use api::Color;
use yew::prelude::*;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) color: Color,
    /// What it is a colour *of*, for anything reading the page aloud. A swatch
    /// is the one thing here that says nothing at all to a reader who cannot see
    /// it, so it says it here or nowhere.
    #[prop_or_default]
    pub(crate) label: Option<AttrValue>,
}

/// **The dot that tells two things with the same name apart.**
///
/// A component rather than a `<span>` written out at each of the three places
/// that draw one, and a generic class rather than `.surface-swatch`: the next
/// thing to need one will not be a surface, and a near-copy is how two lists
/// come to draw the same colour two sizes.
///
/// It draws in `--port-color`, which is what every other coloured thing in the
/// application is drawn in (`api::Style::port_style`), so a swatch and the band
/// on a strip are the same colour said the same way.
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
