use yew::prelude::*;

use crate::ctx::use_ctx;
use crate::l10n::Phrases;
use crate::ui::press;

/// An icon-based connection toggle used in the routing matrix in place of a
/// native checkbox. A connected cell shows a link glyph in the primary colour;
/// an empty cell shows a faint plus that brightens on hover.
#[derive(Properties, PartialEq)]
pub(crate) struct LinkToggleProps {
    pub(crate) checked: bool,
    pub(crate) onclick: Callback<()>,
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) by_rule: bool,
    #[prop_or_default]
    pub(crate) unadopted: bool,
}

#[function_component(LinkToggle)]
pub(crate) fn link_toggle(props: &LinkToggleProps) -> Html {
    let l10n = use_ctx::<Phrases>();

    let onclick = {
        let onclick = props.onclick.clone();
        Callback::from(move |_: MouseEvent| onclick.emit(()))
    };

    let (class, icon, default_title) = match (props.checked, props.by_rule, props.unadopted) {
        (true, true, _) => (
            "livemix-link-toggle livemix-on by-rule",
            "bolt",
            "toggle-by-rule",
        ),
        (true, false, _) => ("livemix-link-toggle livemix-on", "link", "toggle-connected"),
        (false, _, true) => (
            "livemix-link-toggle livemix-unadopted",
            "question-mark-circle",
            "toggle-unadopted",
        ),
        (false, _, false) => (
            "livemix-link-toggle livemix-off",
            "plus",
            "toggle-disconnected",
        ),
    };

    let title = props
        .title
        .clone()
        .unwrap_or_else(|| AttrValue::from(l10n.text(default_title)));

    html! {
        <div {class} role="button" tabindex="0" {onclick} onkeydown={press()} {title}>
            <icon name={icon} />
        </div>
    }
}
