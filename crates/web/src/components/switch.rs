use yew::prelude::*;

use crate::class;
use crate::components::Toggle;
use crate::ctx::use_ctx;
use crate::l10n::Phrases;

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
    let l10n = use_ctx::<Phrases>();

    let onclick = {
        let onchange = props.onchange.clone();
        let on = props.on;
        Callback::from(move |_: MouseEvent| onchange.emit(!on))
    };

    let on = props.on;

    let body = match &props.label {
        Some(label) if props.check => html! {
            <>
                <span class={class::SWITCH_BOX} aria-hidden="true">
                    if on {
                        <icon name="check" class={class::SWITCH_CHECK_ICON} />
                    }
                </span>
                <span>{label.clone()}</span>
            </>
        },
        None if props.check => html! {
            <span class={class::SWITCH_BOX} aria-hidden="true">
                if on {
                    <icon name="check" class={class::SWITCH_CHECK_ICON} />
                }
            </span>
        },
        _ => html! {
            <>
                <span class={plinth::class::SWITCH_TRACK} aria-hidden="true">
                    <span class={plinth::class::SWITCH_THUMB} />
                </span>
                <span>{l10n.text(if on { "settings-on" } else { "settings-off" })}</span>
            </>
        },
    };

    html! {
        <Toggle
            class={classes!(
                class::FORM_SWITCH,
                (!props.check).then(|| plinth::switch(on, false)),
                props.check.then_some(class::FORM_SWITCH_CHECK),
                (props.check && props.label.is_none()).then_some(class::FORM_SWITCH_BARE),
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
