use api::{BusId, PortId, SampleTarget};
use yew::prelude::*;

use crate::{GlobalSamples, gain};

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct LineLevelsProps {
    pub(crate) target: SampleTarget,
    /// Show one specific channel rather than the target as a whole. Used where
    /// the bar sits against a single channel, as in the patchbay.
    #[prop_or_default]
    pub(crate) channel: Option<usize>,
    #[prop_or_default]
    pub(crate) class: Classes,
}

#[function_component(LineLevels)]
pub(crate) fn line_levels(props: &LineLevelsProps) -> Html {
    let samples = use_context::<GlobalSamples>().expect("missing global samples");

    let samples = samples.samples().borrow();
    let levels = samples.get(props.target);

    // A single horizontal bar has no room for a channel each, so a stereo
    // target is summarized by its loudest channel unless one was asked for.
    let sample = match props.channel {
        Some(channel) => levels.channel(channel),
        None => levels.peak(),
    };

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
    Port(PortId),
    /// One source feeding a bus, as its own fader sees it.
    BusInput(BusId, PortId),
    /// A bus master: everything the bus delivers, after its own fader.
    BusMaster(BusId),
}

impl SampleSource {
    /// The metering target this source reads, if any.
    #[inline]
    fn target(self) -> Option<SampleTarget> {
        match self {
            SampleSource::None => None,
            SampleSource::Port(id) => Some(SampleTarget::Port { id }),
            SampleSource::BusInput(bus, port) => Some(SampleTarget::BusInput { bus, port }),
            SampleSource::BusMaster(id) => Some(SampleTarget::Bus { id }),
        }
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct LevelsProps {
    pub(crate) sample_source: SampleSource,
    /// How many channels to show, one meter each. A stereo target draws a pair
    /// of meters beside the fader they share.
    #[prop_or(1)]
    pub(crate) channel: usize,
    #[prop_or_default]
    pub(crate) class: Classes,
}

#[function_component(Level)]
pub(crate) fn level(props: &LevelsProps) -> Html {
    let samples = use_context::<GlobalSamples>().expect("missing global samples");

    let levels = match props.sample_source.target() {
        Some(target) => samples.samples().borrow().get(target),
        None => Default::default(),
    };

    // The cover masks the meter from the top down, so it is the inverse of
    // the level.
    let mut gain =
        100f32 - gain::from_gain(levels.channel(props.channel), &gain::SLIDER_STEPS) as f32 / 10.0;

    if gain < 0.0 {
        gain = 0.0;
    }

    html! {
        <level class={&props.class}>
            <cover style={format!("height: {gain}%")}></cover>
        </level>
    }
}
