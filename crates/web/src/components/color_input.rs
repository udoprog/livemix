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
    #[prop_or_default]
    pub(crate) onroll: Option<Callback<Style>>,
    #[prop_or(true)]
    pub(crate) rollable: bool,
}

/// The colour the native picker opens on when nothing has been chosen and the
/// caller has no answer of its own. It has to open on *something*, and black is
/// what `<input type="color">` falls back to on its own.
const UNCHOSEN: Color = Color::new(0, 0, 0, 0xff);

/// A colour swatch, a die that draws one, and a button that puts it back to
/// [`Color::EMPTY`].
///
/// **A roll writes both halves wherever the caller holds both.**
/// [`Style::seeded`] picks a background *and* the ink to read it through, and
/// [`Style::of_hue`] chose that lightness against [`Style::INK`] rather than for
/// its own sake. Leaving the ink alone is not the same as leaving it at `INK`:
/// an ink that was never set is `Color::EMPTY`, `PortStyle` then leaves
/// `--port-text-color` unsaid, and `port-colour` falls back to the theme's own
/// text: light, on the pale band a roll just made. The way to that state is one
/// press of this control's own clear button, so a caller with a pair takes
/// `onroll` and writes both at once. One holding a single colour (a mixer, a
/// surface, a made thing in the menu) has no ink to disagree with and keeps the
/// background alone.
///
/// `rollable` is off for a field that *is* an ink. A roll there would offer a
/// text colour at the saturation and lightness of a *band*, which no other path
/// on the desk would ever choose; and the one ink the desk does choose is the
/// constant `INK`, which is not something a die says.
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

    // Drawn from `Style::seeded`, which is where every colour the desk picks for
    // itself comes from, so a rolled one is one of that same run. Both halves
    // where the caller holds both; see this component's own note.
    let onroll = {
        let onchange = props.onchange.clone();
        let onroll = props.onroll.clone();

        Callback::from(move |_: MouseEvent| {
            let style = Style::seeded(random_u64());

            match &onroll {
                Some(onroll) => onroll.emit(style),
                None => onchange.emit(style.color),
            }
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
            if props.rollable {
                <button
                    type="button"
                    class="btn"
                    data-test="colour-roll"
                    onclick={onroll}
                    title={l10n.text("colour-random")}
                >
                    <span class="icon dice" />
                </button>
            }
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
