use web_sys::HtmlInputElement;
use yew::prelude::*;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct TextInputProps {
    pub(crate) value: String,
    pub(crate) onsave: Callback<String>,
}

#[function_component(TextInput)]
pub(crate) fn text_input(props: &TextInputProps) -> Html {
    let renaming = use_state(|| None);

    if let Some(value) = &*renaming {
        let oninput = Callback::from({
            let renaming = renaming.clone();

            move |e: InputEvent| {
                let input = e.target_unchecked_into::<HtmlInputElement>();
                renaming.set(Some(input.value()));
            }
        });

        let onsave = props.onsave.reform({
            let renaming = renaming.clone();
            let value = value.clone();

            move |_| {
                renaming.set(None);
                value.clone()
            }
        });

        let onchange = props.onsave.reform({
            let renaming = renaming.clone();
            let value = value.clone();

            move |_| {
                renaming.set(None);
                value.clone()
            }
        });

        let oncancel = Callback::from({
            let renaming = renaming.clone();

            move |_| {
                renaming.set(None);
            }
        });

        html!(
            <section class="inline-form">
                <input type="text" value={value.clone()} {oninput} {onchange} />
                <span class="btn primary" onclick={onsave}>{"Save"}</span>
                <span class="btn" onclick={oncancel}>{"Cancel"}</span>
            </section>
        )
    } else {
        let onclick = Callback::from({
            let renaming = renaming.clone();
            let value = props.value.clone();

            move |_| {
                renaming.set(Some(value.clone()));
            }
        });

        html! {
            html!(<span class="link" title="Click to edit" {onclick}>{props.value.clone()}</span>)
        }
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct ConfirmButtonProps {
    pub(crate) onconfirm: Callback<()>,
    #[prop_or_default]
    pub(crate) class: Classes,
    #[prop_or_default]
    pub(crate) children: Html,
}

#[function_component(ConfirmButton)]
pub(crate) fn confirm_button(props: &ConfirmButtonProps) -> Html {
    let confirm = use_state(|| false);

    let mut class = props.class.clone();
    class.push("btn");

    if *confirm {
        let onconfirm = props.onconfirm.reform({
            let confirm = confirm.clone();

            move |_| {
                confirm.set(false);
                ()
            }
        });

        let oncancel = Callback::from(move |_| {
            confirm.set(false);
        });

        let mut danger = class.clone();
        danger.push("danger");

        let mut primary = class.clone();
        primary.push("primary");

        html! {
            <>
            <div class={danger} onclick={onconfirm}>{"✔"}</div>
            <div class={primary} onclick={oncancel}>{"✖"}</div>
            </>
        }
    } else {
        let onclick = Callback::from(move |_| {
            confirm.set(true);
        });

        html! {
            <div class={class} {onclick}>{props.children.clone()}</div>
        }
    }
}
