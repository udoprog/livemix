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
    /// Wired by somebody else, with nothing here saying it should be.
    ///
    /// Neither connected nor not: the signal really is travelling, and nothing
    /// will put it back once the far end goes. Drawn as a question rather than
    /// as a tick because that is what it is — and a press answers it the way an
    /// empty cell's does, by writing the rule that says so.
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
