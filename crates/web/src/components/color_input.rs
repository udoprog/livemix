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
#[function_component]
pub(crate) fn ColorInput(props: &Props) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");
    let onchange = {
        let onchange = props.onchange.clone();

        Callback::from(move |e: Event| {
            let input: HtmlInputElement = e.target_unchecked_into();

            if let Ok(color) = input.value().parse() {
                onchange.emit(color);
            }
        })
    };

    let empty = props.value == Color::EMPTY;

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
