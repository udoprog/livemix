use yew::prelude::*;

use crate::l10n::L10n;
use crate::ui::ContextMenu;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) prompt: AttrValue,
    pub(crate) cost: AttrValue,
    pub(crate) action: AttrValue,
    pub(crate) anchor: NodeRef,
    pub(crate) onconfirm: Callback<()>,
    pub(crate) oncancel: Callback<()>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
}

/// **Ask before something that cannot be pressed again to undo it.**
#[function_component]
pub(crate) fn Confirm(props: &Props) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");

    let onconfirm = {
        let onconfirm = props.onconfirm.clone();
        Callback::from(move |_: MouseEvent| onconfirm.emit(()))
    };

    html! {
        <ContextMenu
            icon="trash"
            prompt={props.prompt.clone()}
            anchor={props.anchor.clone()}
            on_close={props.oncancel.clone()}
        >
            <p class="form-hint" data-test="confirm-cost">{props.cost.clone()}</p>

            // The one button, and it carries the danger tint every irreversible
            // press in the application does. There is no *cancel* beside it: the
            // way out is anywhere else, which is where a hand that has changed
            // its mind is already going, and a second button would be a choice
            // between two things where there is one.
            <button
                type="button"
                class="btn btn-danger"
                data-test={props.test.clone()}
                title={l10n.text("confirm-hint")}
                onclick={onconfirm}
            >
                <span class="icon trash" />
                <span>{props.action.clone()}</span>
            </button>
        </ContextMenu>
    }
}
