use yew::prelude::*;

use crate::gain;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct LevelsProps {
    /// The gain to visualize.
    pub(crate) sample: f32,
    #[prop_or_default]
    pub(crate) class: Classes,
}

#[function_component(LineLevels)]
pub(crate) fn line_levels(props: &LevelsProps) -> Html {
    let value = gain::from_gain(props.sample, &gain::SLIDER_STEPS) as f32 / 10.0;

    html! {
        <section class="line-levels">
            <section class="line-levels-cover" style={format!("left: {value}%; right: 0px;")}></section>
        </section>
    }
}

#[function_component(Levels)]
pub(crate) fn levels(props: &LevelsProps) -> Html {
    let mut gain = 100f32 - gain::from_gain(props.sample, &gain::SLIDER_STEPS) as f32 / 10.0;

    if gain < 0.0 {
        gain = 0.0;
    }

    let mut class = props.class.clone();
    class.push("levels");

    html! {
        <div {class}>
            <div class="levels-cover" style={format!("height: {gain}%")}></div>
        </div>
    }
}
