//! The menu that answers "which effect", and the gap that asks it.
//!
//! Adding an effect used to be a row of every kind there is, drawn beside a
//! chain whether or not anything was being added: a permanent list of what is
//! *not* on the strip, sitting next to the one list that says what is. The
//! kinds are behind a press now — and the press is made in the gap the effect
//! will land in, so where it goes and what it is are the one gesture rather
//! than an add followed by a drag to put it right.
//!
//! One list, shared by every surface that offers the choice, because a kind
//! missing from one of two copies is an effect that can only be added from the
//! other window and no way to find out why.

use api::{Insertion, PluginKind};
use yew::prelude::*;

use crate::l10n::{L10n, args};
use crate::ui::ContextMenu;

/// The icon standing for a kind of effect.
///
/// Every surface that names a kind draws this one, so a picture learned in the
/// menu is the picture found on the rail afterwards.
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
    /// The element the menu is placed against — the gap being added into, or
    /// the button that opened it.
    pub(crate) anchor: NodeRef,
    pub(crate) l10n: L10n,
    /// Which side of the fader the pick will land on, which is the whole of
    /// what the heading has to say: the gap is already the thing the menu is
    /// pointing at.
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
                class="btn plugin-pick"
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
            { for kinds }
        </ContextMenu>
    }
}
