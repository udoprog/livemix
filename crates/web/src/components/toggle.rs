use yew::prelude::*;

use crate::l10n::L10n;

/// An icon-based connection toggle used in the patchbay matrices in place of a
/// native checkbox. A connected cell shows a link glyph in the primary colour;
/// an empty cell shows a faint plus that brightens on hover.
#[derive(Properties, PartialEq)]
pub(crate) struct ToggleProps {
    pub(crate) checked: bool,
    pub(crate) onclick: Callback<()>,
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) by_rule: bool,
    #[prop_or_default]
    pub(crate) unadopted: bool,
}

#[function_component(Toggle)]
pub(crate) fn toggle(props: &ToggleProps) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");

    let onclick = {
        let onclick = props.onclick.clone();
        Callback::from(move |_: MouseEvent| onclick.emit(()))
    };

    let (class, icon, default_title) = match (props.checked, props.by_rule, props.unadopted) {
        (true, true, _) => ("link-toggle on by-rule", "icon bolt", "toggle-by-rule"),
        (true, false, _) => ("link-toggle on", "icon link", "toggle-connected"),
        // Ahead of the empty cell, since what it is *not* is unwired: a faint
        // plus over a link carrying audio is the one reading that is wrong.
        (false, _, true) => (
            "link-toggle unadopted",
            "icon question-mark-circle",
            "toggle-unadopted",
        ),
        (false, _, false) => ("link-toggle off", "icon plus", "toggle-disconnected"),
    };

    let title = props
        .title
        .clone()
        .unwrap_or_else(|| AttrValue::from(l10n.text(default_title)));

    html! {
        <div {class} {onclick} {title}>
            <span class={icon} />
        </div>
    }
}
