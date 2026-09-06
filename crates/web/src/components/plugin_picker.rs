//! The menu that answers "which effect", and the gap that asks it.

use api::{Insertion, PluginKind};
use yew::prelude::*;

use crate::l10n::{L10n, args};
use crate::ui::{ContextMenu, MenuItem};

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
        PluginKind::Voice => "microphone",
        PluginKind::Pitch => "arrows-up-down",
        PluginKind::Synth => "musical-note",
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
            <MenuItem
                key={kind.short()}
                class="plugin-pick"
                test="plugin-pick"
                kind={kind.short()}
                {onclick}
            >
                <icon name={plugin_icon(kind)} class="menu-glyph" aria-hidden="true" />
                <span>{kind.label()}</span>
            </MenuItem>
        }
    });

    html! {
        <ContextMenu
            icon="plus"
            class="plugin-picker"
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
