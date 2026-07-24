use api::Kind;
use yew::prelude::*;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// The layout currently selected.
    pub(crate) value: Kind,
    pub(crate) onchange: Callback<Kind>,
}

/// A mono/stereo two-button toggle for a port or bus channel layout.
///
/// The `Unknown` sentinel renders as mono, matching how it behaves at runtime.
#[function_component]
pub(crate) fn KindSelect(props: &Props) -> Html {
    let is_stereo = props.value.is_stereo();

    let mono_classes = classes!("btn", (!is_stereo).then_some("active"));
    let stereo_classes = classes!("btn", is_stereo.then_some("active"));

    let on_mono = props.onchange.reform(|_: MouseEvent| Kind::Mono);
    let on_stereo = props.onchange.reform(|_: MouseEvent| Kind::Stereo);

    html! {
        <>
            <span class={mono_classes} onclick={on_mono} title="One channel">{"Mono"}</span>
            <span class={stereo_classes} onclick={on_stereo} title="Two channels, one fader and a meter each">{"Stereo"}</span>
        </>
    }
}
