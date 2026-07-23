use yew::prelude::*;

/// An icon-based connection toggle used in the patchbay matrices in place of a
/// native checkbox. A connected cell shows a link glyph in the primary colour;
/// an empty cell shows a faint plus that brightens on hover.
///
/// The component is purely presentational: it renders from `checked` and fires
/// `onclick` when clicked, leaving the caller to decide what toggling means
/// (add/remove a graph link, enable/disable a bus link, …).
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
    let onclick = {
        let onclick = props.onclick.clone();
        Callback::from(move |_: MouseEvent| onclick.emit(()))
    };

    let (class, icon, default_title) = if props.checked {
        (
            "link-toggle on",
            "icon link",
            "Connected — click to disconnect",
        )
    } else {
        ("link-toggle off", "icon plus", "Click to connect")
    };

    let title = props
        .title
        .clone()
        .unwrap_or_else(|| AttrValue::from(default_title));

    html! {
        <div {class} {onclick} {title}>
            <span class={icon} />
        </div>
    }
}
