//! A colour, drawn as a colour and nothing else — and the colour a thing
//! nobody has coloured is drawn in.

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

/// **The colour a thing nobody has coloured is drawn in**, worked out from its
/// own identifier.
pub(crate) fn auto_color(id: u64) -> Color {
    const GOLDEN: u64 = 0x9e37_79b9_7f4a_7c15;

    let hue = (id.wrapping_mul(GOLDEN) >> 40) % 360;
    hsl(hue as f64, 0.62, 0.55)
}

/// HSL to the colour everything else here is said in.
fn hsl(hue: f64, saturation: f64, lightness: f64) -> Color {
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let sector = hue / 60.0;
    let second = chroma * (1.0 - (sector % 2.0 - 1.0).abs());
    let base = lightness - chroma / 2.0;

    let (r, g, b) = match sector as u32 {
        0 => (chroma, second, 0.0),
        1 => (second, chroma, 0.0),
        2 => (0.0, chroma, second),
        3 => (0.0, second, chroma),
        4 => (second, 0.0, chroma),
        _ => (chroma, 0.0, second),
    };

    let byte = |v: f64| ((v + base) * 255.0).round().clamp(0.0, 255.0) as u8;

    Color::new(byte(r), byte(g), byte(b), 0xff)
}
