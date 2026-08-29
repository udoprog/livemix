use api::{Color, Style};
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::l10n::L10n;
use crate::ui::random_u64;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) value: Color,
    pub(crate) onchange: Callback<Color>,
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
    #[prop_or(Color::EMPTY)]
    pub(crate) auto: Color,
}

/// The colour the native picker opens on when nothing has been chosen and the
/// caller has no answer of its own. It has to open on *something*, and black is
/// what `<input type="color">` falls back to on its own.
const UNCHOSEN: Color = Color::new(0, 0, 0, 0xff);

/// A colour swatch, a die that draws one, and a button that puts it back to
/// [`Color::EMPTY`].
#[function_component]
pub(crate) fn ColorInput(props: &Props) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");
    let onchange = {
        let onchange = props.onchange.clone();

        Callback::from(move |e: Event| {
            let input: HtmlInputElement = e.target_unchecked_into();

            // An unparseable value is left alone rather than written back as
            // something else, so the picker keeps showing whatever it holds.
            if let Ok(color) = input.value().parse() {
                onchange.emit(color);
            }
        })
    };

    let empty = props.value == Color::EMPTY;

    // Opening the picker on an unchosen colour is choosing the black it opens on:
    // `change` only fires on a value that differs from what the element holds, so
    // from "none" black is the one colour the picker can never report. Committing
    // it here makes it reachable, and the button beside this is the way back.
    // What it opens on: the chosen colour, the caller's `auto`, or black.
    let shown = match (empty, props.auto) {
        (true, Color::EMPTY) => UNCHOSEN,
        (true, auto) => auto,
        (false, _) => props.value,
    };

    let onopen = {
        let onchange = props.onchange.clone();

        Callback::from(move |_: MouseEvent| {
            if empty {
                onchange.emit(shown);
            }
        })
    };

    // Rolled through `Style::seeded`, which is where every colour the desk picks
    // for itself comes from, so a drawn one is one of that same run. The ink is
    // left alone: `of_hue` picks its lightness to be read through `Style::INK`.
    let onroll = {
        let onchange = props.onchange.clone();

        Callback::from(move |_: MouseEvent| {
            onchange.emit(Style::seeded(random_u64()).color);
        })
    };

    let onclear = {
        let onchange = props.onchange.clone();

        Callback::from(move |_: MouseEvent| {
            if !empty {
                onchange.emit(Color::EMPTY);
            }
        })
    };

    let (clear_class, clear_title) = if empty {
        (classes!("btn", "disabled"), "colour-none")
    } else {
        (classes!("btn"), "colour-clear")
    };

    // `<input type="color">` only takes `#rrggbb`. `Color::EMPTY` prints its
    // alpha and would be rejected outright, so the alpha is dropped and the
    // picker opens on whatever `shown` resolved to.
    let value = format!(
        "#{:02x}{:02x}{:02x}",
        shown.red(),
        shown.green(),
        shown.blue()
    );

    html! {
        <div class="segmented">
            <input
                class="input-color"
                type="color"
                {value}
                onclick={onopen}
                {onchange}
                title={props.title.clone()} />
            // Beside the picker rather than after the way back, since drawing a
            // colour and choosing one are the two ways this arrives at one and
            // clearing is the way out of either.
            <button
                type="button"
                class="btn"
                onclick={onroll}
                title={l10n.text("colour-random")}
            >
                <span class="icon dice" />
            </button>
            // A button, because it is pressed: a `<span>` with an `onclick` is
            // a control Tab never lands on and Enter does nothing to.
            <button
                type="button"
                class={clear_class}
                onclick={onclear}
                title={l10n.text(clear_title)}
            >
                <span class="icon backspace" />
            </button>
        </div>
    }
}
