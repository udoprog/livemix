use yew::prelude::*;

use crate::class;
use crate::ctx::use_ctx;
use crate::l10n::Phrases;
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
    /// The glyph that stands for what is about to happen. Most of these are a
    /// removal, so the default is the bin; a warning that is not one says so
    /// here rather than telling somebody their project is about to be thrown
    /// away.
    #[prop_or(AttrValue::Static("trash"))]
    pub(crate) icon: AttrValue,
    /// Whether answering puts the hand back where it was, as
    /// [`ContextMenu`]'s own `restore_focus` does.
    #[prop_or_default]
    pub(crate) restore_focus: bool,
    /// Choices about how the action is taken, standing between the warning
    /// and the press that takes it.
    #[prop_or_default]
    pub(crate) children: Html,
}

/// **Ask before something that cannot be pressed again to undo it.**
#[function_component]
pub(crate) fn Confirm(props: &Props) -> Html {
    let l10n = use_ctx::<Phrases>();

    let onconfirm = {
        let onconfirm = props.onconfirm.clone();
        Callback::from(move |_: MouseEvent| onconfirm.emit(()))
    };

    html! {
        <ContextMenu
            icon={props.icon.clone()}
            prompt={props.prompt.clone()}
            anchor={props.anchor.clone()}
            on_close={props.oncancel.clone()}
            danger=true
            restore_focus={props.restore_focus}
            anchor_focus=true
        >
            <menu-note data-test="confirm-cost">{props.cost.clone()}</menu-note>
            {props.children.clone()}

            <sockel::MenuItem
                danger=true
                icon={html! { <icon name={props.icon.clone()} class={classes!(class::MENU_GLYPH, class::DANGER)} /> }}
                testid={props.test.clone()}
                title={l10n.text("confirm-hint")}
                onclick={onconfirm}
            >
                {props.action.clone()}
            </sockel::MenuItem>
        </ContextMenu>
    }
}
