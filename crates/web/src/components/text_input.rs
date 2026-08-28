use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::l10n::L10n;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) value: AttrValue,
    #[prop_or_default]
    pub(crate) placeholder: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) oninput: Callback<String>,
    #[prop_or_default]
    pub(crate) onchange: Callback<String>,
    #[prop_or_default]
    pub(crate) onblur: Callback<()>,
    #[prop_or_default]
    pub(crate) onkeydown: Callback<KeyboardEvent>,
    #[prop_or_default]
    pub(crate) onreset: Option<Callback<()>>,
    #[prop_or_default]
    pub(crate) reset_title: Option<AttrValue>,
}

/// **A text field joined to the way back to its default**, which is
/// [`ColorInput`] for a string: the same `.segmented` group, the same
/// `backspace` glyph, the same rule that the button is there but inert when
/// there is nothing to give up.
#[function_component]
pub(crate) fn TextInput(props: &Props) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");

    let oninput = {
        let oninput = props.oninput.clone();

        Callback::from(move |e: InputEvent| {
            let input: HtmlInputElement = e.target_unchecked_into();
            oninput.emit(input.value());
        })
    };

    let onchange = {
        let onchange = props.onchange.clone();

        Callback::from(move |e: Event| {
            let input: HtmlInputElement = e.target_unchecked_into();
            onchange.emit(input.value());
        })
    };

    let onblur = props.onblur.reform(|_: FocusEvent| ());
    let onkeydown = props.onkeydown.clone();

    // Judged on what is *shown* rather than on what is stored: a draft typed
    // over an empty name is something to give up too, and a button that went
    // dead the moment a field it is joined to was typed into would be reading
    // the wrong half of the pair.
    let empty = props.value.is_empty();

    let reset = props.onreset.as_ref().map(|onreset| {
        let onclick = {
            let onreset = onreset.clone();

            Callback::from(move |_: MouseEvent| {
                if !empty {
                    onreset.emit(());
                }
            })
        };

        let title = match (empty, &props.reset_title) {
            (true, _) => l10n.text("input-reset-none"),
            (false, Some(title)) => title.clone(),
            (false, None) => l10n.text("input-reset"),
        };

        let test = props
            .test
            .as_ref()
            .map(|test| AttrValue::from(format!("{test}-reset")));

        html! {
            <button
                type="button"
                class={classes!("btn", empty.then_some("disabled"))}
                data-test={test}
                {title}
                {onclick}
            >
                <span class="icon backspace" />
            </button>
        }
    });

    html! {
        <div class="segmented">
            <input
                class="input-text"
                type="text"
                data-test={props.test.clone()}
                title={props.title.clone()}
                placeholder={props.placeholder.clone()}
                value={props.value.clone()}
                {oninput}
                {onchange}
                {onblur}
                {onkeydown} />
            {reset}
        </div>
    }
}
