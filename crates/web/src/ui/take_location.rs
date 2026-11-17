//! **Copy a take's path, and open the folder it lives in.** Every place a
//! take's identity is shown - its own menu, the player, the note editor, the
//! set-aside list - offers this same pair, so it is built once here instead
//! of by hand in each of them.

use yew::prelude::*;

use crate::class;
use crate::ctx::use_ctx;
use crate::l10n::Phrases;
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
    /// The class of both presses, sockel's button beside a menu identity.
    #[prop_or_else(|| Classes::from(sockel::class::BUTTON))]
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
    let l10n = use_ctx::<Phrases>();
    let global = use_ctx::<Global>();
    let revealing = use_state_eq(|| false);

    let onclick_copy = {
        let path = props.path.to_string();
        Callback::from(move |_: MouseEvent| crate::ui::copy(&path))
    };

    let onclick_reveal = {
        let folder = props.folder;
        let revealing = revealing.clone();
        Callback::from(move |_: MouseEvent| {
            if *revealing {
                return;
            }
            revealing.set(true);
            let done = {
                let revealing = revealing.clone();
                Callback::from(move |()| revealing.set(false))
            };
            match folder {
                TakeFolder::Recording(recording_id) => {
                    global.reveal_take_with_callback(recording_id, done)
                }
                TakeFolder::Retired => global.reveal_retired_with_callback(done),
            }
        })
    };

    html! {
        <>
            <button
                type="button"
                class={classes!(props.button_class.clone(), sockel::class::ICON)}
                data-test={props.copy_test.clone()}
                title={l10n.text("tracks-take-copy-path")}
                onclick={onclick_copy}
            >
                <icon name="clipboard-document" class={props.icon_class.clone()} />
            </button>
            <button
                type="button"
                class={classes!(props.button_class.clone(), sockel::class::ICON, (*revealing).then_some(class::DISABLED))}
                data-test={props.reveal_test.clone()}
                disabled={*revealing}
                aria-busy={revealing.to_string()}
                title={l10n.text("tracks-take-reveal")}
                onclick={onclick_reveal}
            >
                <icon name={if *revealing { "arrow-path" } else { "folder-open" }} class={classes!(props.icon_class.clone(), (*revealing).then_some(class::ACTION_SPINNER))} />
            </button>
        </>
    }
}
