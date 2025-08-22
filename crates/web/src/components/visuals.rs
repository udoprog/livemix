use api::{BusUuid, Link, PortUuid};
use yew::prelude::*;

use crate::{GlobalSamples, gain};

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct LineLevelsProps {
    pub(crate) port_id: PortUuid,
    #[prop_or_default]
    pub(crate) class: Classes,
}

#[function_component(LineLevels)]
pub(crate) fn line_levels(props: &LineLevelsProps) -> Html {
    let samples = use_context::<GlobalSamples>().expect("missing global samples");

    let samples = samples.samples().borrow();

    let sample = samples.get(props.port_id);
    let value = gain::from_gain(sample, &gain::SLIDER_STEPS) as f32 / 10.0;

    html! {
        <section class="line-levels">
            <section class="line-levels-cover" style={format!("left: {value}%; right: 0px;")}></section>
        </section>
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SampleSource {
    #[default]
    None,
    Port(PortUuid),
    Bus(BusUuid, Link),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct LevelsProps {
    pub(crate) sample_source: SampleSource,
    #[prop_or_default]
    pub(crate) class: Classes,
}

#[function_component(Levels)]
pub(crate) fn levels(props: &LevelsProps) -> Html {
    let samples = use_context::<GlobalSamples>().expect("missing global samples");

    let sample = match props.sample_source {
        SampleSource::None => 0.0,
        SampleSource::Port(port_id) => samples.samples().borrow().get(port_id),
        SampleSource::Bus(bus_id, link) => samples.bus_samples().borrow().get(bus_id, link),
    };

    let mut gain = 100f32 - gain::from_gain(sample, &gain::SLIDER_STEPS) as f32 / 10.0;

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
