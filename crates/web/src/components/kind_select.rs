use api::Kind;
use yew::prelude::*;

use crate::components::{Choice, Select};
use crate::ctx::use_ctx;
use crate::l10n::Phrases;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) value: Kind,
    pub(crate) onchange: Callback<Kind>,
    #[prop_or(false)]
    pub(crate) allow_none: bool,
}

/// Which channel layout a port or bus carries, as the one button every closed
/// choice in the application is.
#[function_component]
pub(crate) fn KindSelect(props: &Props) -> Html {
    let l10n = use_ctx::<Phrases>();

    let current = match props.value {
        Kind::Unknown => Kind::Mono,
        kind => kind,
    };

    let mut options = vec![
        Choice::new(Kind::Mono, l10n.text("kind-mono")).key("mono"),
        Choice::new(Kind::Stereo, l10n.text("kind-stereo")).key("stereo"),
    ];

    if props.allow_none {
        options.insert(
            0,
            Choice::new(Kind::None, l10n.text("kind-none")).key("none"),
        );
    }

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
