//! A colour, drawn as a colour and nothing else — and the colour a thing
//! nobody has coloured is drawn in.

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

/// **The colour a thing nobody has coloured is drawn in**, worked out from its
/// own identifier.
///
/// A mixer's and a surface's identifiers are already random `u64`s, so there is
/// nothing to draw and nothing to store: the randomness a colour wants is
/// randomness the thing already has. A colour *derived* from the identity is
/// also stable in the one way a stored one would not be — it survives a payload
/// this build cannot read, and two browsers looking at one session agree about
/// it without either having written anything down.
///
/// The mixing step is a 64-bit Fibonacci hash. Identifiers are random, so the
/// low bits alone would do; multiplying by the golden ratio and taking the top
/// bits is what makes the *sequence* spread — two things made a moment apart
/// still land far away from each other on the wheel, which is the whole point.
///
/// Fully saturated and mid-light, so one colour reads on either desk: the
/// swatches are small, and a pale one is a grey dot on a light panel while a
/// deep one is a hole on a dark one.
///
/// Here rather than beside either caller: a mixer and a surface stand in the
/// same menu, and two spellings of this would be two things told apart by
/// colours from two different wheels.
pub(crate) fn auto_color(id: u64) -> Color {
    const GOLDEN: u64 = 0x9e37_79b9_7f4a_7c15;

    let hue = (id.wrapping_mul(GOLDEN) >> 40) % 360;
    hsl(hue as f64, 0.62, 0.55)
}

/// HSL to the colour everything else here is said in.
///
/// Written out because it is four lines and one dependency fewer, and because
/// what is wanted is one point on the wheel rather than a colour space: every
/// call has the same saturation and lightness and differs only in the hue.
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
