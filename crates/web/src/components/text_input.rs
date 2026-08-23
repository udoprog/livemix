use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::l10n::L10n;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// What the field is showing: whatever is stored, or the draft being typed
    /// over it.
    pub(crate) value: AttrValue,
    /// **What the field falls back to when it is left empty**, drawn as the
    /// placeholder. The whole reason this component exists: a field with a
    /// default is one that can be given up, where a field without one can only
    /// be blanked.
    #[prop_or_default]
    pub(crate) placeholder: Option<AttrValue>,
    /// Tooltip on the field. The button beside it carries its own.
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
    /// `data-test` on the field; the button answers to the same name with
    /// `-reset` on the end, so a test naming the field names the way back from
    /// it without either side saying the word twice.
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    /// Every keystroke.
    #[prop_or_default]
    pub(crate) oninput: Callback<String>,
    /// The field, finished with: what a caller writing straight through to the
    /// server listens to instead of `oninput`, so a row every other browser is
    /// watching is not written once per letter.
    #[prop_or_default]
    pub(crate) onchange: Callback<String>,
    /// The field, left. What commits a draft.
    #[prop_or_default]
    pub(crate) onblur: Callback<()>,
    /// Whatever else the caller answers keys with: Enter to commit, Escape to
    /// put a half-typed name back. Which keys those are is the caller's, since
    /// only it knows what it is holding.
    #[prop_or_default]
    pub(crate) onkeydown: Callback<KeyboardEvent>,
    /// The way back to the default. Absent for a field that has none, and then
    /// there is no button at all — an empty group would be a control promising
    /// something it cannot do.
    #[prop_or_default]
    pub(crate) onreset: Option<Callback<()>>,
    /// What that button says, where the field has something better to say than
    /// the generic sentence: a lane called after what it records has a reason
    /// worth spelling out, where a name is just a name.
    #[prop_or_default]
    pub(crate) reset_title: Option<AttrValue>,
}

/// **A text field joined to the way back to its default**, which is
/// [`ColorInput`] for a string: the same `.segmented` group, the same
/// `backspace` glyph, the same rule that the button is there but inert when
/// there is nothing to give up.
///
/// A field whose only way back was to select what is in it and delete it is one
/// where the default is a thing you have to know exists. The reset says so, and
/// the placeholder beside it says what it is.
///
/// [`ColorInput`]: super::ColorInput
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
