use yew::prelude::*;

use crate::class;
use crate::ctx::use_ctx;
use crate::l10n::Phrases;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) rate: u32,
    pub(crate) channels: u8,
    pub(crate) format: api::SampleFormat,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    /// Draw the readouts in one sunken track, as a form does.
    #[prop_or_default]
    pub(crate) track: bool,
}

/// What some audio is: how fast, how wide, and what its samples are.
#[function_component]
pub(crate) fn Format(props: &Props) -> Html {
    let l10n = use_ctx::<Phrases>();

    html! {
        <div class={classes!(class::SEGMENTED, class::FORMAT, props.track.then_some(class::FORMAT_TRACK))} data-test={props.test.clone()}>
            {cell(&l10n, "format-rate", rate(&l10n, props.rate))}
            {cell(&l10n, "format-channels", props.channels.max(1).to_string())}
            {cell(&l10n, "format-samples", l10n.text(label(props.format)).to_string())}
        </div>
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct MidiProps {
    pub(crate) rate: u32,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    /// Draw the readouts in one sunken track, as a form does.
    #[prop_or_default]
    pub(crate) track: bool,
}

/// MIDI timestamps share the graph clock, but messages are not audio samples.
#[function_component]
pub(crate) fn MidiFormat(props: &MidiProps) -> Html {
    let l10n = use_ctx::<Phrases>();
    html! {
        <div class={classes!(class::SEGMENTED, class::FORMAT, props.track.then_some(class::FORMAT_TRACK))} data-test={props.test.clone()}>
            {cell(&l10n, "format-timestamp-rate", rate(&l10n, props.rate))}
            {cell(&l10n, "format-events", l10n.text("format-midi-events").to_string())}
        </div>
    }
}

fn rate(l10n: &Phrases, rate: u32) -> String {
    if rate == 0 {
        "-".to_string()
    } else {
        l10n.msg(
            "format-rate-value",
            &crate::l10n::args([("rate", rate.to_string())]),
        )
    }
}

fn cell(l10n: &Phrases, label: &str, value: String) -> Html {
    field(l10n, label, value, None)
}

/// **One labelled readout, as [`Format`] and [`MidiFormat`] draw them.**
/// Anything else that says what something *is* wears the same face, so a person
/// meets one shape rather than one per place that had to say it. `title` is for
/// a value that has more to say than fits beside its label.
pub(crate) fn field(l10n: &Phrases, label: &str, value: String, title: Option<AttrValue>) -> Html {
    html! {
        <readout class={class::FORMAT_FIELD} {title}>
            <span class={class::FORM_HINT}>{l10n.text(label)}</span>
            <span class={class::FORM_VALUE}>{value}</span>
        </readout>
    }
}

/// What one sample format is called.
fn label(format: api::SampleFormat) -> &'static str {
    match format {
        api::SampleFormat::Float32 => "format-float32",
        api::SampleFormat::Int16 => "format-int16",
        api::SampleFormat::Int24 => "format-int24",
        api::SampleFormat::Int32 => "format-int32",
    }
}
