use yew::prelude::*;

use crate::l10n::L10n;

/// An icon-based connection toggle used in the patchbay matrices in place of a
/// native checkbox. A connected cell shows a link glyph in the primary colour;
/// an empty cell shows a faint plus that brightens on hover.
///
/// The component is purely presentational: it renders from `checked` and fires
/// `onclick` when clicked, leaving the caller to decide what toggling means
/// (add/remove a graph link, enable/disable a bus link, and so on).
#[derive(Properties, PartialEq)]
pub(crate) struct ToggleProps {
    /// Whether the connection currently exists.
    pub(crate) checked: bool,
    /// Fired when the toggle is clicked.
    pub(crate) onclick: Callback<()>,
    /// Optional tooltip; a sensible default is used when omitted.
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
}

#[function_component(Toggle)]
pub(crate) fn toggle(props: &ToggleProps) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");

    let onclick = {
        let onclick = props.onclick.clone();
        Callback::from(move |_: MouseEvent| onclick.emit(()))
    };

    let (class, icon, default_title) = if props.checked {
        ("link-toggle on", "icon link", "toggle-connected")
    } else {
        ("link-toggle off", "icon plus", "toggle-disconnected")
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
