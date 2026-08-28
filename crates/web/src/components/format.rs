use yew::prelude::*;

use crate::l10n::L10n;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) rate: u32,
    pub(crate) channels: u8,
    pub(crate) format: api::SampleFormat,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
}

/// What some audio is: how fast, how wide, and what its samples are.
#[function_component]
pub(crate) fn Format(props: &Props) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");

    let rate = if props.rate == 0 {
        "-".to_string()
    } else {
        l10n.msg(
            "format-rate-value",
            &crate::l10n::args([("rate", props.rate.to_string())]),
        )
    };

    let cell = |label: &str, value: String| {
        html! {
            <readout class="format-field">
                <span class="form-hint">{l10n.text(label)}</span>
                <span class="form-value">{value}</span>
            </readout>
        }
    };

    html! {
        <div class="segmented format" data-test={props.test.clone()}>
            {cell("format-rate", rate)}
            {cell("format-channels", props.channels.max(1).to_string())}
            {cell("format-samples", l10n.text(label(props.format)).to_string())}
        </div>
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
