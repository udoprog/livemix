use yew::prelude::*;

use crate::l10n::L10n;
use crate::ui::ContextMenu;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// What is about to happen, as a heading. A verb and what it acts on —
    /// *Remove this take* — because the button below repeats the verb alone.
    pub(crate) prompt: AttrValue,
    /// What it costs, in a sentence.
    ///
    /// **The whole reason a prompt is worth putting up.** "Are you sure" asks a
    /// question the presser has already answered; what they have not been told
    /// is what goes with it — the routes and the chain that leave with a strip,
    /// the audio that leaves with the last take on a recording. A confirmation
    /// with nothing to say is a keystroke, so this is not optional.
    pub(crate) cost: AttrValue,
    /// What the button says. The act itself, in a word or two.
    pub(crate) action: AttrValue,
    /// The button the prompt is placed against, which is the one that armed it.
    pub(crate) anchor: NodeRef,
    /// Do it.
    pub(crate) onconfirm: Callback<()>,
    /// Put the prompt away without doing it, which is also what pressing
    /// anywhere else means.
    pub(crate) oncancel: Callback<()>,
    /// What a browser test presses the confirming button by.
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
}

/// **Ask before something that cannot be pressed again to undo it.**
///
/// A menu against the button that armed it, rather than a dialog: the thing
/// being removed stays on screen beside the question, which is the whole of what
/// makes the question answerable. Pressing anywhere else is the cancel, because
/// the safe answer should be the one a hand gives by accident.
///
/// One component, because there were two and they had drifted: a strip put up
/// this menu, and a session grew a row of three buttons in place that said the
/// same thing in a different shape — so "confirm a removal" looked like two
/// different gestures depending on what was being removed.
///
/// It says what the act *costs* rather than asking whether you are sure. Sure is
/// something the presser already decided; what a removal takes with it is not,
/// and it differs every time — a take with company is a row going away, the last
/// take on a recording takes the audio, a lane takes everything on it.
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
