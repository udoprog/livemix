use yew::prelude::*;

use crate::l10n::L10n;
use crate::ui::Help;

/// A centered overlay dialog. Clicking the dimmed backdrop or the close button
/// fires `on_close`; clicks inside the dialog are contained so they don't close
/// it. Purely presentational: the caller owns whether it is mounted.
#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
    /// What holds for the dialog as a whole rather than for any one of its
    /// fields, kept beside the title for the same reason a field's explanation
    /// is kept beside its label.
    #[prop_or_default]
    pub(crate) help: Option<AttrValue>,
    pub(crate) children: Children,
    pub(crate) on_close: Callback<()>,
}

#[function_component(Modal)]
pub(crate) fn modal(props: &Props) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");

    let on_backdrop = {
        let on_close = props.on_close.clone();
        Callback::from(move |_: MouseEvent| on_close.emit(()))
    };

    let on_button = {
        let on_close = props.on_close.clone();
        Callback::from(move |_: MouseEvent| on_close.emit(()))
    };

    html! {
        <div class="modal-background" onclick={on_backdrop}>
            <div class="modal" onclick={Callback::from(|e: MouseEvent| e.stop_propagation())}>
                <div class="modal-header">
                    if let Some(ref title) = props.title {
                        <h2 class="modal-title">
                            {title.clone()}

                            if let Some(ref help) = props.help {
                                <Help text={help.clone()} />
                            }
                        </h2>
                    }

                    <button class="modal-close" title={l10n.text("window-close")} onclick={on_button}>
                        <span class="icon x-mark" />
                    </button>
                </div>

                <div class="modal-content">
                    { for props.children.iter() }
                </div>
            </div>
        </div>
    }
}
