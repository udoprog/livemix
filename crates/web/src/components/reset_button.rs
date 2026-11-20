use crate::class;
use yew::prelude::*;

/// The `.segmented` reset button shared by [`TextInput`](super::TextInput)
/// and [`ColorSelect`](super::ColorSelect): `.disabled`-styled but still
/// present when `empty`, rather than disappearing. Each caller's `onclick`
/// is what makes the click itself a no-op.
pub(crate) fn reset_button(
    empty: bool,
    test: Option<AttrValue>,
    title: AttrValue,
    onclick: Callback<MouseEvent>,
) -> Html {
    html! {
        <sockel::Button
            class={classes!(empty.then_some(class::DISABLED))}
            icon={html! { <icon name="backspace" /> }}
            unavailable={empty}
            testid={test}
            {title}
            {onclick}
        />
    }
}
