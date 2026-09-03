//! The two layout primitives: children along one axis, with a gap between them.

use yew::prelude::*;

/// Children across, spaced by the house gap.
pub(crate) fn row(children: impl IntoIterator<Item = Html>) -> Html {
    row_with(Classes::new(), children)
}

/// The same, carrying classes of its own: `gap-sm`, `gap-lg`, `gap-none` for a
/// gap other than the default, `wrap` to let the run fall onto a new line, and
/// `center` to align items along the cross axis instead of stretching them.
pub(crate) fn row_with(
    class: impl Into<Classes>,
    children: impl IntoIterator<Item = Html>,
) -> Html {
    let class = class.into();

    html! {
        <row {class}>{for children}</row>
    }
}

/// Children down, spaced by the house gap.
pub(crate) fn col(children: impl IntoIterator<Item = Html>) -> Html {
    col_with(Classes::new(), children)
}

/// The same, carrying classes of its own: `gap-sm`, `gap-lg` and `gap-none` for
/// a gap other than the default, and `center` to align items along the cross
/// axis instead of stretching them. The element is `<column>` because `<col>`
/// is already HTML's void table-column element and cannot hold children.
pub(crate) fn col_with(
    class: impl Into<Classes>,
    children: impl IntoIterator<Item = Html>,
) -> Html {
    let class = class.into();

    html! {
        <column {class}>{for children}</column>
    }
}
