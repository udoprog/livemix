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
    /// Connected by a rule that names more than this one cell.
    ///
    /// Drawn differently and, deliberately, not undone by a press: what made
    /// the connection is a rule covering other ports too, and unticking one of
    /// them would have to either delete that rule or narrow it behind the
    /// user's back. The press goes to wherever the rule can be read instead.
    #[prop_or_default]
    pub(crate) by_rule: bool,
}

#[function_component(Toggle)]
pub(crate) fn toggle(props: &ToggleProps) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");

    let onclick = {
        let onclick = props.onclick.clone();
        Callback::from(move |_: MouseEvent| onclick.emit(()))
    };

    let (class, icon, default_title) = match (props.checked, props.by_rule) {
        (true, true) => ("link-toggle on by-rule", "icon bolt", "toggle-by-rule"),
        (true, false) => ("link-toggle on", "icon link", "toggle-connected"),
        (false, _) => ("link-toggle off", "icon plus", "toggle-disconnected"),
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
