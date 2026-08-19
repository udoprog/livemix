//! The introduction livemix puts up over the workspace, and the notes it puts up
//! when it has grown something worth pointing at.
//!
//! **This is the one thing in livemix that is not a window.** Every panel is
//! docked, opened from the status bar and remembered in the layout, and that is
//! right for everything somebody arranges for themselves — but what is being
//! arranged is exactly what a first-run introduction is *about*, so a tutorial
//! that had to be found among the windows would be a tutorial nobody found. It
//! is put up by the state it describes rather than by a press, and it goes away
//! for good the moment it is answered; see [`crate::tutorial`] for how "for
//! good" is stored.
//!
//! **There is one press all the same**, in the windows menu, and it asks for the
//! introduction *whole* rather than for whatever is still owed — which is
//! nothing at all for the reader most likely to press it.
//!
//! It draws itself through the portal for the reason every popover does: a
//! floating window is a stacking context, and an overlay written inside one is
//! painted underneath the window beside it.

use api::TutorialConfig;
use yew::prelude::*;

use crate::l10n::L10n;
use crate::state::Global;
use crate::tutorial::{self, Section};
use crate::ui::{PortalHost, markdown};

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// How much of the introduction has been read, as the root decoded it.
    pub(crate) config: TutorialConfig,
    /// Whether somebody asked to read it again, from the windows menu.
    ///
    /// **Asked for, it shows every section rather than the ones still owed** —
    /// what a reader who has answered it wants back is the introduction, not the
    /// empty set of things they have not seen. It also overrules a sheet that
    /// was put away a moment ago, which is the whole of what asking for it means.
    pub(crate) asked: bool,
    /// Say that the sheet is done, so a press that asked for it does not go on
    /// asking. Emitted by both answers, since either takes it off the screen.
    pub(crate) onclose: Callback<()>,
}

#[function_component]
pub(crate) fn Tutorial(props: &Props) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");
    let global = use_context::<Global>().expect("missing global");
    let portal = use_context::<PortalHost>().expect("missing portal host");

    // Which of the owed sections is being read, and whether this page has been
    // put away. Neither is stored: **closing is for now and answering is for
    // good**, which is what "shown in every new window until you say otherwise"
    // means said as state.
    let page = use_state(|| 0usize);
    let closed = use_state(|| false);

    // Asked for, the whole introduction; otherwise what is still owed. A reader
    // who has answered it and wants it back is asking for the introduction, and
    // the sections they have not seen are none of them.
    let sections = if props.asked {
        tutorial::sections().iter().collect::<Vec<_>>()
    } else {
        tutorial::owed(&props.config)
    };

    if (*closed && !props.asked) || sections.is_empty() {
        return Html::default();
    }

    // A section list that shrank under a page already turned — somebody
    // answering this in another browser while it is open here — reads as the
    // last one rather than as nothing at all.
    let at = (*page).min(sections.len() - 1);
    let section: &Section = sections[at];

    let onclose = {
        let closed = closed.clone();
        let asked = props.onclose.clone();

        Callback::from(move |_: MouseEvent| {
            closed.set(true);
            asked.emit(());
        })
    };

    // **Answering it is one write and no bookkeeping**: the cutoff goes to what
    // this build ships and every section below it is answered with it. Applied,
    // announced and sent by `Global::set_config`, which is the only door an
    // application-level setting has.
    //
    // It also stops the *asking*: a sheet somebody opened from the menu is on
    // screen because of the press and not because of the cutoff, so writing one
    // without answering the other would leave it standing over its own answer.
    let ondone = {
        let global = global.clone();
        let config = props.config;
        let asked = props.onclose.clone();

        Callback::from(move |_: MouseEvent| {
            asked.emit(());

            let Some(payload) = tutorial::read_everything(&config).encode() else {
                return;
            };

            global.set_config(TutorialConfig::KEY, payload, TutorialConfig::SCOPE);
        })
    };

    let turn = |to: usize| {
        let page = page.clone();
        Callback::from(move |_: MouseEvent| page.set(to))
    };

    // A run of sections is paged rather than scrolled into one document: each
    // was written about one thing, and a reader who has already been told the
    // first is being shown the rest of them for the first time.
    let pager = (sections.len() > 1).then(|| {
        html! {
            <span class="segmented">
                <button
                    type="button"
                    class={classes!("btn", (at == 0).then_some("disabled"))}
                    data-test="tutorial-back"
                    disabled={at == 0}
                    onclick={turn(at.saturating_sub(1))}
                    title={l10n.text("tutorial-back")}
                >
                    <span class="icon arrow-left" />
                </button>

                <span class="tutorial-page" data-test="tutorial-page">
                    {format!("{}/{}", at + 1, sections.len())}
                </span>

                <button
                    type="button"
                    class={classes!("btn", (at + 1 == sections.len()).then_some("disabled"))}
                    data-test="tutorial-next"
                    disabled={at + 1 == sections.len()}
                    onclick={turn(at + 1)}
                    title={l10n.text("tutorial-next")}
                >
                    <span class="icon arrow-right" />
                </button>
            </span>
        }
    });

    portal.draw(html! {
        <tutorial-overlay data-test="tutorial">
            <tutorial-panel>
                <header class="columns">
                    <span class={classes!("icon", section.kind.icon())} aria-hidden="true" />

                    <div class="rows fill">
                        <h2 data-test="tutorial-title">{section.title}</h2>
                        <p class="form-hint">{l10n.text(section.kind.key())}</p>
                    </div>

                    // The same press as the button below, in the place every
                    // panel in the application carries one.
                    <button
                        type="button"
                        class="btn"
                        data-test="tutorial-close"
                        onclick={onclose.clone()}
                        title={l10n.text("dismiss")}
                    >
                        <span class="icon x-mark" />
                    </button>
                </header>

                <tutorial-body data-test="tutorial-body">
                    {markdown::render(section.body, &tutorial::image)}
                </tutorial-body>

                <footer class="columns">
                    {pager}

                    <span class="fill" />

                    <button
                        type="button"
                        class="btn"
                        data-test="tutorial-done"
                        onclick={ondone}
                    >
                        <span class="icon check" />
                        <span>{l10n.text("tutorial-done")}</span>
                    </button>

                    <button
                        type="button"
                        class="btn btn-primary"
                        data-test="tutorial-later"
                        onclick={onclose}
                    >
                        <span>{l10n.text("tutorial-later")}</span>
                    </button>
                </footer>
            </tutorial-panel>
        </tutorial-overlay>
    })
}
