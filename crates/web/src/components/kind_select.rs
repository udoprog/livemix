use api::Kind;
use yew::prelude::*;

use crate::components::{Choice, Select};
use crate::l10n::L10n;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// The layout currently selected.
    pub(crate) value: Kind,
    pub(crate) onchange: Callback<Kind>,
}

/// Which channel layout a port or bus carries, as the one button every closed
/// choice in the application is.
///
/// **Two named answers, which is a `Select` and not a `Switch`.** What separates
/// the two is whether one answer is the *absence* of the other — a muted strip
/// is either still heard or not — and stereo is not the lack of mono. It was a
/// run of two buttons, which is the shape every other closed choice was in
/// before the settings pages were settled, and the last one left in it.
///
/// The `Unknown` sentinel is resolved to mono before anything is drawn, which is
/// how it behaves at runtime: the button, the answer lit in the menu and what
/// the port actually does are then one reading rather than three.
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
