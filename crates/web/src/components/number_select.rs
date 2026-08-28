//! A number picked from a handful, or typed when none of them is the one.

use yew::prelude::*;

use crate::components::{Choice, NumberField, Select, include_current};
use crate::l10n::L10n;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) current: usize,
    pub(crate) options: Vec<usize>,
    pub(crate) min: usize,
    pub(crate) max: usize,
    pub(crate) prompt: AttrValue,
    #[prop_or_default]
    pub(crate) help: Option<AttrValue>,
    pub(crate) onchange: Callback<usize>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
}

#[function_component]
pub(crate) fn NumberSelect(props: &Props) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");

    let mut options = props
        .options
        .iter()
        .map(|&value| Choice::new(value, value.to_string()).key(value.to_string()))
        .collect::<Vec<_>>();

    // Or a typed count leaves the button naming nothing, which reads as the
    // setting having been lost. See `include_current`.
    include_current(
        &mut options,
        props.current,
        props.current.to_string(),
        props.current.to_string(),
    );

    // The field carries the number whatever it is, offered or not: this is one
    // setting, and a field that emptied itself the moment the answer was on the
    // list would be the same answer said in two places and only sometimes.
    let current = props.current;
    let (min, max) = (props.min, props.max);
    let test = props.test.clone();

    let extra = {
        let onchange = props.onchange.clone();

        Callback::from(move |close: Callback<()>| {
            let onchange = onchange.clone();

            // Committing what was typed puts the menu away exactly as picking a
            // row does: one gesture, one answer, one menu going down.
            let on_commit = Callback::from(move |value| {
                close.emit(());
                onchange.emit(value);
            });

            html! {
                <NumberField<usize>
                    value={Some(current)}
                    {min}
                    {max}
                    {on_commit}
                    title={l10n.text("number-custom")}
                    test={test.clone().map(|test| AttrValue::from(format!("{test}-custom")))}
                />
            }
        })
    };

    html! {
        <Select<usize>
            current={props.current}
            {options}
            prompt={props.prompt.clone()}
            help={props.help.clone()}
            onchange={props.onchange.clone()}
            test={props.test.clone()}
            {extra}
        />
    }
}
