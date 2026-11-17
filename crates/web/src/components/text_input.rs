use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::class;
use crate::components::reset_button;
use crate::ctx::use_ctx;
use crate::l10n::Phrases;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) value: AttrValue,
    #[prop_or_default]
    pub(crate) class: Classes,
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
    /// Presses joined to the field after it, such as a way to pick the value.
    #[prop_or_default]
    pub(crate) children: Html,
    /// Presses joined after the way back, which answer for something other
    /// than the text, such as its colour.
    #[prop_or_default]
    pub(crate) trailing: Html,
}

/// **A text field joined to the way back to its default**, which is
/// [`ColorSelect`](super::ColorSelect) for a string: the same `.segmented`
/// group, the same `backspace` glyph, the same rule that the button is there
/// but inert when there is nothing to give up.
///
/// **What is typed is held here**, rather than read back off the value the field
/// was given. Yew writes a value it is handed straight into the field whenever
/// the two disagree, so a field in a window that repaints on its own -- a plugin
/// editor, whose meters move -- would otherwise take back every keystroke as it
/// arrived. See [`crate::components::NumberField`], which learned it first.
#[function_component]
pub(crate) fn TextInput(props: &Props) -> Html {
    let l10n = use_ctx::<Phrases>();

    let typed = use_state_eq(|| props.value.clone());

    {
        let typed = typed.clone();

        use_effect_with(props.value.clone(), move |value| typed.set(value.clone()));
    }

    let oninput = {
        let typed = typed.clone();
        let forward = props.oninput.clone();

        Callback::from(move |e: InputEvent| {
            let input: HtmlInputElement = e.target_unchecked_into();
            let value = input.value();
            typed.set(AttrValue::from(value.clone()));
            forward.emit(value);
        })
    };

    let onchange = {
        let typed = typed.clone();
        let forward = props.onchange.clone();

        Callback::from(move |e: Event| {
            let input: HtmlInputElement = e.target_unchecked_into();
            let value = input.value();
            typed.set(AttrValue::from(value.clone()));
            forward.emit(value);
        })
    };

    let onblur = props.onblur.reform(|_: FocusEvent| ());
    let onkeydown = props.onkeydown.clone();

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
            (true, _) => l10n.text("input-reset-none").into(),
            (false, Some(title)) => title.clone(),
            (false, None) => l10n.text("input-reset").into(),
        };

        let test = props
            .test
            .as_ref()
            .map(|test| AttrValue::from(format!("{test}-reset")));

        reset_button(empty, test, title, onclick)
    });

    html! {
        <div class={classes!(class::JOINED, props.class.clone())}>
            <input
                class={classes!(class::INPUT_TEXT, class::SOFT_FIELD)}
                type="text"
                data-test={props.test.clone()}
                title={props.title.clone()}
                placeholder={props.placeholder.clone()}
                value={(*typed).clone()}
                {oninput}
                {onchange}
                {onblur}
                {onkeydown} />
            {props.children.clone()}
            {reset}
            {props.trailing.clone()}
        </div>
    }
}
