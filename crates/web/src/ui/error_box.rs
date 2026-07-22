use yew::prelude::*;

use crate::error::RcError;
use crate::l10n::L10n;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) error: RcError,
    pub(crate) onclearerror: Callback<()>,
}

#[function_component]
pub(crate) fn ErrorBox(props: &Props) -> Html {
    let l10n = use_context::<L10n>().expect("Expected l10n in context");

    let onclick = {
        let onclearerror = props.onclearerror.clone();
        Callback::from(move |_| onclearerror.emit(()))
    };

    // The first source is our own `Message`, which we localize; the rest are
    // causes handed to us by libraries (websocket), left in their own text.
    let head = l10n.text(props.error.message.key());
    let causes = props.error.sources().skip(1);

    html! {
        <div class="columns gap error-box">
            <div class="rows fill">
                <p>{head}</p>
                { for causes.map(|e| html! { <p>{e.to_string()}</p> }) }
            </div>

            <button class="btn" {onclick} title={l10n.text("dismiss")}>
                <span class="icon x-mark" />
            </button>
        </div>
    }
}
