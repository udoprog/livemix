//! Everything livemix ships to be read, in one panel: the introduction it puts
//! up unasked, the notes it puts up when it has grown something worth pointing
//! at, and the manual behind both.
//!
//! **This is the one thing in livemix that is not a window.** Every panel is
//! docked, opened from the status bar and remembered in the layout, and that is
//! right for everything somebody arranges for themselves — but what is being
//! arranged is exactly what a first-run introduction is *about*, so help that
//! had to be found among the windows would be help nobody found. It is put up by
//! the state it describes rather than by a press, and the introduction goes away
//! for good the moment it is answered; see [`crate::help`] for how "for good" is
//! stored.
//!
//! **There is one press all the same**, in the windows menu, and it asks for the
//! whole manual rather than for whatever is still owed — which is nothing at all
//! for the reader most likely to press it.
//!
//! # Owed, and asked for
//!
//! The same panel answers two questions, and which it is answering is the whole
//! of what `asked` means:
//!
//! - **Owed**: the pages this reader has not been shown, in the order they
//!   happened. Paged through one at a time with no rail, because a reader being
//!   told something for the first time is being told it — a table of contents
//!   beside the introduction is an invitation to go somewhere else before
//!   reading the one page that was put up for them.
//! - **Asked for**: the manual, whole, with every page in a rail down the left.
//!   Nothing here is owed and nothing is answered by reading it.
//!
//! It draws itself through the portal for the reason every popover does: a
//! floating window is a stacking context, and an overlay written inside one is
//! painted underneath the window beside it.

use api::TutorialConfig;
use yew::prelude::*;

use crate::help::{self, Page};
use crate::l10n::L10n;
use crate::state::Global;
use crate::ui::{PortalHost, markdown};

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// How much of the introduction has been read, as the root decoded it.
    pub(crate) config: TutorialConfig,
    /// Whether somebody asked for it, from the windows menu.
    ///
    /// **Asked for, it is the whole manual** — what a reader who has answered
    /// the introduction wants back is something to read, not the empty set of
    /// things they have not seen. It also overrules a sheet that was put away a
    /// moment ago, which is the whole of what asking for it means.
    pub(crate) asked: bool,
    /// Say that the panel is done, so a press that asked for it does not go on
    /// asking. Emitted by every answer, since each takes it off the screen.
    pub(crate) onclose: Callback<()>,
}

#[function_component]
pub(crate) fn Help(props: &Props) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");
    let global = use_context::<Global>().expect("missing global");
    let portal = use_context::<PortalHost>().expect("missing portal host");

    // Where the reader is, and whether this panel has been put away. Neither is
    // stored: **closing is for now and answering is for good**, which is what
    // "shown in every new window until you say otherwise" means said as state.
    //
    // One state for both shapes: paging the owed run and picking off the rail
    // are the same question — which page is on screen — asked two ways.
    let at = use_state(|| 0usize);
    let closed = use_state(|| false);

    // Asked for, the manual; otherwise what is still owed.
    let pages: Vec<&Page> = if props.asked {
        help::pages().iter().collect()
    } else {
        help::owed(&props.config)
    };

    if (*closed && !props.asked) || pages.is_empty() {
        return Html::default();
    }

    // A run that shrank under a page already turned — somebody answering this in
    // another browser while it is open here — reads as the last one rather than
    // as nothing at all.
    let index = (*at).min(pages.len() - 1);
    let page = pages[index];

    let onclose = {
        let closed = closed.clone();
        let asked = props.onclose.clone();

        Callback::from(move |_: MouseEvent| {
            closed.set(true);
            asked.emit(());
        })
    };

    // **Answering it is one write and no bookkeeping**: the cutoff goes to what
    // this build ships and every page below it is answered with it. Applied,
    // announced and sent by `Global::set_config`, which is the only door an
    // application-level setting has.
    //
    // It also stops the *asking*: a panel somebody opened from the menu is on
    // screen because of the press and not because of the cutoff, so writing one
    // without answering the other would leave it standing over its own answer.
    let ondone = {
        let global = global.clone();
        let config = props.config;
        let asked = props.onclose.clone();

        Callback::from(move |_: MouseEvent| {
            asked.emit(());

            let Some(payload) = help::read_everything(&config).encode() else {
                return;
            };

            global.set_config(TutorialConfig::KEY, payload, TutorialConfig::SCOPE);
        })
    };

    let turn = |to: usize| {
        let at = at.clone();
        Callback::from(move |_: MouseEvent| at.set(to))
    };

    // **A page names another by its `id`, and going there is a press.** A
    // destination this does not answer for is left an ordinary link, opened in a
    // tab of its own — livemix is a mixer somebody is *using*, and a link that
    // navigated would take a running desk off the screen.
    //
    // Only within the run being shown: a link out of an owed page into the
    // manual would be a way out of the one page that was put up to be read, and
    // there is nothing behind it to come back to.
    let go = {
        let at = at.clone();
        let ids = pages.iter().map(|page| page.id.clone()).collect::<Vec<_>>();

        move |dest: &str| {
            // A destination that is not a page at all is a URL, and is left one.
            help::page(dest)?;

            // And one that is a page but is not in the run being shown has
            // nowhere to go: an owed page links into the manual, and the manual
            // is not on screen yet.
            let to = ids.iter().position(|id| id == dest)?;
            let at = at.clone();
            Some(Callback::from(move |_: MouseEvent| at.set(to)))
        }
    };

    let links = markdown::Links {
        image: &help::image,
        go: &go,
    };

    // **The manual gets a rail; what is owed does not.** See the module header:
    // a table of contents beside a page somebody was handed is a way out of the
    // one page that was put up for them.
    let rail = props.asked.then(|| {
        let rows = pages.iter().enumerate().map(|(n, entry)| {
            let onclick = turn(n);

            html! {
                <button
                    type="button"
                    class={classes!("help-page", (n == index).then_some("active"))}
                    data-test="help-page"
                    data-page={entry.id.clone()}
                    aria-pressed={(n == index).to_string()}
                    {onclick}
                >
                    <span class={classes!("icon", entry.kind.icon())} aria-hidden="true" />
                    <span class="fill">{entry.title.clone()}</span>
                </button>
            }
        });

        html! { <help-rail data-test="help-rail">{ for rows }</help-rail> }
    });

    // A run of owed pages is paged rather than scrolled into one document: each
    // was written about one thing, and a reader who has already been told the
    // first is being shown the rest of them for the first time. The manual has
    // its rail instead, which says where a page sits as well as going to it.
    let pager = (!props.asked && pages.len() > 1).then(|| {
        html! {
            <span class="segmented">
                <button
                    type="button"
                    class={classes!("btn", (index == 0).then_some("disabled"))}
                    data-test="help-back"
                    disabled={index == 0}
                    onclick={turn(index.saturating_sub(1))}
                    title={l10n.text("help-back")}
                >
                    <span class="icon arrow-left" />
                </button>

                <span class="help-position" data-test="help-position">
                    {format!("{}/{}", index + 1, pages.len())}
                </span>

                <button
                    type="button"
                    class={classes!("btn", (index + 1 == pages.len()).then_some("disabled"))}
                    data-test="help-next"
                    disabled={index + 1 == pages.len()}
                    onclick={turn(index + 1)}
                    title={l10n.text("help-next")}
                >
                    <span class="icon arrow-right" />
                </button>
            </span>
        }
    });

    // Reading the manual answers nothing, so it is not offered the answer: the
    // press that says "I have read this" belongs to the pages that were put up
    // unasked, and on the manual it would be a button that marks an
    // introduction read from a page that is not it.
    let done = (!props.asked).then(|| {
        html! {
            <button type="button" class="btn" data-test="help-done" onclick={ondone}>
                <span class="icon check" />
                <span>{l10n.text("help-done")}</span>
            </button>
        }
    });

    portal.draw(html! {
        <help-overlay data-test="help" data-asked={props.asked.to_string()}>
            <help-panel class={classes!(props.asked.then_some("help-manual"))}>
                <header class="columns">
                    <span class={classes!("icon", page.kind.icon())} aria-hidden="true" />

                    <div class="rows fill">
                        <h2 data-test="help-title">{page.title.clone()}</h2>
                        <p class="form-hint">{l10n.text(page.kind.key())}</p>
                    </div>

                    // The same press as the button below, in the place every
                    // panel in the application carries one.
                    <button
                        type="button"
                        class="btn"
                        data-test="help-close"
                        onclick={onclose.clone()}
                        title={l10n.text("dismiss")}
                    >
                        <span class="icon x-mark" />
                    </button>
                </header>

                <help-content>
                    {rail}

                    <help-body data-test="help-body">
                        {markdown::render(&page.body, &links)}
                    </help-body>
                </help-content>

                <footer class="columns">
                    {pager}

                    <span class="fill" />

                    {done}

                    <button
                        type="button"
                        class="btn btn-primary"
                        data-test="help-later"
                        onclick={onclose}
                    >
                        <span>{l10n.text("help-later")}</span>
                    </button>
                </footer>
            </help-panel>
        </help-overlay>
    })
}
