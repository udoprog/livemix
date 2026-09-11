//! **Copy a take's path, and open the folder it lives in.** Every place a
//! take's identity is shown - its own menu, the player, the note editor, the
//! set-aside list - offers this same pair, so it is built once here instead
//! of by hand in each of them.

use yew::prelude::*;

use crate::ctx::use_ctx;
use crate::l10n::L10n;
use crate::state::Global;

/// Where "open its folder" reaches on the server. A live take names its own
/// recording, so the server - never the client - is the one that resolves
/// which directory that is. A retired take has no recording of its own any
/// more, and every one of them already lives in the one directory the server
/// reveals on its own.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum TakeFolder {
    Recording(api::RecordingId),
    Retired,
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// What copying puts on the clipboard.
    pub(crate) path: AttrValue,
    pub(crate) folder: TakeFolder,
    /// `"btn"` beside a menu identity, `"entity-action"` in a table row.
    #[prop_or_else(|| Classes::from("btn"))]
    pub(crate) button_class: Classes,
    /// Sized against a menu identity with `"identity-glyph"`; left empty
    /// where the surrounding row already sizes its own icons.
    #[prop_or_default]
    pub(crate) icon_class: Classes,
    pub(crate) copy_test: AttrValue,
    pub(crate) reveal_test: AttrValue,
}

#[function_component(TakeLocation)]
pub(crate) fn take_location(props: &Props) -> Html {
    let l10n = use_ctx::<L10n>();
    let global = use_ctx::<Global>();

    let onclick_copy = {
        let path = props.path.to_string();
        Callback::from(move |_: MouseEvent| crate::ui::copy(&path))
    };

    let onclick_reveal = {
        let folder = props.folder;
        Callback::from(move |_: MouseEvent| match folder {
            TakeFolder::Recording(recording_id) => global.reveal_take(recording_id),
            TakeFolder::Retired => global.reveal_retired_takes(),
        })
    };

    html! {
        <>
            <button
                type="button"
                class={props.button_class.clone()}
                data-test={props.copy_test.clone()}
                title={l10n.text("tracks-take-copy-path")}
                onclick={onclick_copy}
            >
                <icon name="clipboard-document" class={props.icon_class.clone()} />
            </button>
            <button
                type="button"
                class={props.button_class.clone()}
                data-test={props.reveal_test.clone()}
                title={l10n.text("tracks-take-reveal")}
                onclick={onclick_reveal}
            >
                <icon name="folder-open" class={props.icon_class.clone()} />
            </button>
        </>
    }
}
