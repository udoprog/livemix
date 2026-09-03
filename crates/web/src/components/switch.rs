use yew::prelude::*;

use crate::components::Toggle;
use crate::ctx::use_ctx;
use crate::l10n::L10n;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) on: bool,
    pub(crate) onchange: Callback<bool>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) disabled: bool,
    #[prop_or_default]
    pub(crate) check: bool,
    #[prop_or_default]
    pub(crate) label: Option<AttrValue>,
}

/// A setting that is on or off, as the one button it is.
#[function_component]
pub(crate) fn Switch(props: &Props) -> Html {
    let l10n = use_ctx::<L10n>();

    let onclick = {
        let onchange = props.onchange.clone();
        let on = props.on;
        Callback::from(move |_: MouseEvent| onchange.emit(!on))
    };

    let on = props.on;

    let body = match &props.label {
        Some(label) if props.check => html! {
            <>
                <span class="switch-box" aria-hidden="true">
                    if on {
                        <span class="icon switch-check-icon check" />
                    }
                </span>
                <span>{label.clone()}</span>
            </>
        },
        None if props.check => html! {
            <span class="switch-box" aria-hidden="true">
                if on {
                    <span class="icon switch-check-icon check" />
                }
            </span>
        },
        _ => html! {
            <>
                <span
                    class={classes!("icon", "form-switch-icon", if on { "check" } else { "x-mark" })}
                    aria-hidden="true"
                />
                <span>{l10n.text(if on { "settings-on" } else { "settings-off" })}</span>
            </>
        },
    };

    html! {
        <Toggle
            class={classes!(
                "form-switch",
                props.check.then_some("form-switch-check"),
                (props.check && props.label.is_none()).then_some("form-switch-bare"),
            )}
            active={on}
            pressed={on}
            disabled={props.disabled}
            test={props.test.clone()}
            title={props.title.clone()}
            {onclick}
        >
            {body}
        </Toggle>
    }
}
