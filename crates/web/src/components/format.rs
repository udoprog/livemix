use yew::prelude::*;

use crate::l10n::L10n;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// Frames a second. `0` is not known yet — a graph that has not reported,
    /// or a file livemix could make nothing of — and is drawn as a dash rather
    /// than as a zero, which is a rate nothing has.
    pub(crate) rate: u32,
    /// How many channels are interleaved. `0` is read as one, exactly as it is
    /// everywhere else here.
    pub(crate) channels: u8,
    /// What the samples are.
    pub(crate) format: api::SampleFormat,
    /// What a browser test finds it by, on the run rather than on each cell:
    /// what is being asked about is *the format*, which is the three together.
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
}

/// What some audio is: how fast, how wide, and what its samples are.
///
/// **Read only, and the same three wherever they are shown.** A take's file and
/// the signal a lane records are the same three facts about audio, so they are
/// one component rather than two lists that happen to agree today — and neither
/// is a thing to *set*. What a file holds is a fact about the file, and what a
/// lane records follows entirely from the strip it taps and the rate the graph
/// is running at; a field that let either be typed over would be a surface
/// offering to change something it cannot.
///
/// One `.segmented` run rather than three fields side by side, because that is
/// what makes them line up: each cell is the same two lines — what it is over
/// what it says — and each takes an equal share of the run, so the labels sit on
/// one line and the values on the one below whatever their lengths. Laid out
/// individually they were three boxes of three different widths with their
/// labels at three different places.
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
///
/// A `match` rather than a formatted key, so a format added to
/// [`api::SampleFormat`] is a compile error here rather than a missing string.
fn label(format: api::SampleFormat) -> &'static str {
    match format {
        api::SampleFormat::Float32 => "format-float32",
        api::SampleFormat::Int16 => "format-int16",
        api::SampleFormat::Int24 => "format-int24",
        api::SampleFormat::Int32 => "format-int32",
    }
}
