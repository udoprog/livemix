use api::Color;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::l10n::L10n;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// The colour as it is currently stored. [`Color::EMPTY`] means none has
    /// been chosen.
    pub(crate) value: Color,
    /// Fired with the picked colour, or with [`Color::EMPTY`] when cleared.
    pub(crate) onchange: Callback<Color>,
    /// Tooltip on the swatch. The clear button carries its own.
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
    /// **What the caller draws when nothing has been chosen**, where it draws
    /// something: a surface has a colour worked out from its own identifier, so
    /// "none chosen" there is a colour on screen rather than the absence of one.
    ///
    /// Left [`Color::EMPTY`] by a caller that really does draw nothing — a port,
    /// a bus — which is every caller but the surface, and is why it defaults to
    /// that rather than to a colour of this component's own.
    ///
    /// It changes two things and no more: the swatch opens on it, and picking it
    /// out of the picker is a *chosen* colour like any other. What it does not
    /// change is what clearing means; see the button below.
    #[prop_or(Color::EMPTY)]
    pub(crate) auto: Color,
}

/// The colour the native picker opens on when nothing has been chosen and the
/// caller has no answer of its own. It has to open on *something*, and black is
/// what `<input type="color">` falls back to on its own.
const UNCHOSEN: Color = Color::new(0, 0, 0, 0xff);

/// A colour swatch with a button that puts it back to [`Color::EMPTY`].
///
/// The native picker has no way to say "none": it always hands back an opaque
/// `#rrggbb`, and black is a colour someone may have chosen on purpose. So
/// clearing is a button of its own rather than a value the picker can reach.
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

    // Opening the picker on an unchosen colour *is* choosing the black it opens
    // on. `change` only fires on a value that differs from the one the element
    // already holds, so from "none" (where the element is showing black
    // because it must show something), picking black is the one colour the
    // picker can never report, and the swatch stayed empty however many times
    // it was chosen. Committing it here is what makes it reachable; the button
    // beside this one is the way back out, one press away, and it is the button
    // that means "none" in the first place.
    // What it opens on: the chosen colour, the caller's `auto` where there is
    // one, and black where there is not.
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
