use api::Kind;
use yew::prelude::*;

use crate::l10n::L10n;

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
    let l10n = use_context::<L10n>().expect("missing l10n");
    let is_stereo = props.value.is_stereo();

    let mono_classes = classes!("btn", (!is_stereo).then_some("active"));
    let stereo_classes = classes!("btn", is_stereo.then_some("active"));

    let on_mono = props.onchange.reform(|_: MouseEvent| Kind::Mono);
    let on_stereo = props.onchange.reform(|_: MouseEvent| Kind::Stereo);

    // **A button, because it is pressed.** A `<span>` with an `onclick` is a
    // control Tab never lands on and Enter does nothing to, and this is a
    // setting in a form of them. `aria-pressed` for the same reason a `Switch`
    // carries it: a state that is only a colour is one nothing can be asked
    // about, this suite included.
    html! {
        <>
            <button
                type="button"
                class={mono_classes}
                data-test="kind-mono"
                aria-pressed={(!is_stereo).to_string()}
                onclick={on_mono}
                title={l10n.text("kind-mono-hint")}
            >
                {l10n.text("kind-mono")}
            </button>
            <button
                type="button"
                class={stereo_classes}
                data-test="kind-stereo"
                aria-pressed={is_stereo.to_string()}
                onclick={on_stereo}
                title={l10n.text("kind-stereo-hint")}
            >
                {l10n.text("kind-stereo")}
            </button>
        </>
    }
}
