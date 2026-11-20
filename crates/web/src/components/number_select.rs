//! A number picked from a handful, or typed when none of them is the one.

use yew::prelude::*;

use crate::components::{Choice, Number, Select, include_current};
use crate::ctx::use_ctx;
use crate::l10n::Phrases;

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
    /// Whether the menu the button opens is headed by what the question is.
    /// Nothing here heads the button, which shows a bare number either way, so
    /// a number that has to be told apart from its neighbours needs the caller
    /// to say which it is. See [`Select`].
    #[prop_or(true)]
    pub(crate) menu_headed: bool,
    /// Draw the button as a soft field. See [`Select`].
    #[prop_or(true)]
    pub(crate) soft: bool,
    /// Grow into the room beside it. See [`Select`].
    #[prop_or(true)]
    pub(crate) fill: bool,
}

#[function_component]
pub(crate) fn NumberSelect(props: &Props) -> Html {
    let l10n = use_ctx::<Phrases>();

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
            menu_headed={props.menu_headed}
            soft={props.soft}
            fill={props.fill}
            custom={Some(custom)}
        />
    }
}
