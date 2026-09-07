//! A number picked from a handful, or typed when none of them is the one.

use yew::prelude::*;

use crate::components::{Choice, Number, Select, include_current};
use crate::ctx::use_ctx;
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
    /// Whether the answers are headed by what the question is. A bare number in
    /// a row of them says nothing about which number it is; the heading is
    /// where the prompt and its explanation are read.
    #[prop_or_default]
    pub(crate) headed: bool,
}

#[function_component]
pub(crate) fn NumberSelect(props: &Props) -> Html {
    let l10n = use_ctx::<L10n>();

    let mut options = props
        .options
        .iter()
        .map(|&value| Choice::new(value, value.to_string()).key(value.to_string()))
        .collect::<Vec<_>>();

    include_current(
        &mut options,
        props.current,
        props.current.to_string(),
        props.current.to_string(),
    );

    let custom =
        Number::new(Some(props.current), props.min, props.max).title(l10n.text("number-custom"));

    html! {
        <Select<usize>
            current={props.current}
            {options}
            prompt={props.prompt.clone()}
            help={props.help.clone()}
            onchange={props.onchange.clone()}
            test={props.test.clone()}
            headed={props.headed}
            custom={Some(custom)}
        />
    }
}
