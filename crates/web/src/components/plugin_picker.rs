//! The menu that answers "which effect", and the gap that asks it.

use api::{Insertion, PluginKind};
use yew::prelude::*;

use crate::l10n::{L10n, args};
use crate::ui::ContextMenu;

/// The icon standing for a kind of effect.
pub(crate) fn plugin_icon(kind: PluginKind) -> &'static str {
    match kind {
        PluginKind::Eq => "adjustments-horizontal",
        PluginKind::Compressor => "arrows-pointing-in",
        PluginKind::Expander => "arrows-pointing-out",
        PluginKind::Reverb => "cube-transparent",
        PluginKind::Generator => "signal",
        PluginKind::Limiter => "shield-check",
        PluginKind::Align => "arrows-right-left",
        PluginKind::Delay => "arrow-uturn-left",
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) anchor: NodeRef,
    pub(crate) l10n: L10n,
    pub(crate) insertion: Insertion,
    pub(crate) on_close: Callback<()>,
    pub(crate) on_pick: Callback<PluginKind>,
}

#[function_component(PluginPicker)]
pub(crate) fn plugin_picker(props: &Props) -> Html {
    let kinds = PluginKind::ALL.iter().copied().map(|kind| {
        let on_pick = props.on_pick.clone();
        let onclick = Callback::from(move |_: MouseEvent| on_pick.emit(kind));

        html! {
            <button
                key={kind.short()}
                type="button"
                class="menu-item plugin-pick"
                data-test="plugin-pick"
                data-kind={kind.short()}
                {onclick}
            >
                <span class={classes!("icon", plugin_icon(kind))} aria-hidden="true" />
                <span>{kind.label()}</span>
            </button>
        }
    });

    html! {
        <ContextMenu
            icon="plus"
            class="plugin-picker"
            // A prompt rather than a label: `ContextMenu` draws the header only
            // when it has one, and appends a question mark to a label. This is
            // a heading over a list, not a question with an answer.
            prompt={props.l10n.msg(
                "fx-add-title",
                &args([("side", props.insertion.label())]),
            )}
            anchor={props.anchor.clone()}
            on_close={props.on_close.clone()}
        >
            <menu-group>{ for kinds }</menu-group>
        </ContextMenu>
    }
}
