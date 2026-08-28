use api::Kind;
use yew::prelude::*;

use crate::components::{Choice, Select};
use crate::l10n::L10n;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) value: Kind,
    pub(crate) onchange: Callback<Kind>,
}

/// Which channel layout a port or bus carries, as the one button every closed
/// choice in the application is.
#[function_component]
pub(crate) fn KindSelect(props: &Props) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");

    let current = if props.value.is_stereo() {
        Kind::Stereo
    } else {
        Kind::Mono
    };

    let options = vec![
        Choice::new(Kind::Mono, l10n.text("kind-mono")).key("mono"),
        Choice::new(Kind::Stereo, l10n.text("kind-stereo")).key("stereo"),
    ];

    html! {
        <Select<Kind>
            {current}
            {options}
            prompt={l10n.text("config-layout")}
            help={l10n.text("kind-hint")}
            test="kind"
            onchange={props.onchange.clone()}
        />
    }
}
