use yew::prelude::*;

use crate::gain;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct LineLevelsProps {
    /// The gain to visualize.
    pub(crate) gain: f32,
}

#[function_component(LineLevels)]
pub(crate) fn line_levels(props: &LineLevelsProps) -> Html {
    let left = gain::from_gain(props.gain, &gain::SLIDER_STEPS) / 10;
    let value = 100 - left;

    html! {
        <section class="line-levels">
            <section class="line-levels-cover" style={format!("left: {left}%; width: {value}%;")}></section>
        </section>
    }
}
