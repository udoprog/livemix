//! Everything livemix ships to be read, in one panel: the introduction it puts up
//! unasked, the notes it puts up when it has grown something worth pointing at,
//! and the manual behind both.

use std::cell::Cell;

use api::TutorialConfig;
use web_sys::{HtmlInputElement, ScrollIntoViewOptions, ScrollLogicalPosition};
use yew::prelude::*;

use crate::ctx::use_ctx;
use crate::help::{self, Page};
use crate::l10n::L10n;
use crate::state::Global;
use crate::ui::{PortalHost, markdown};

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) config: TutorialConfig,
    pub(crate) asked: bool,
    pub(crate) onclose: Callback<()>,
}

#[function_component]
pub(crate) fn Help(props: &Props) -> Html {
    let l10n = use_ctx::<L10n>();
    let global = use_ctx::<Global>();
    let portal = use_ctx::<PortalHost>();

    let at = use_state(|| 0usize);
    let closed = use_state(|| false);

    let query = use_state(String::new);
    let hit = use_state(|| 0usize);

    let found = use_node_ref();

    let pages: Vec<&Page> = if props.asked {
        help::pages().iter().collect()
    } else {
        help::owed(&props.config)
    };

    // Every hook below has to run on every render, closed or not, empty pages
    // or not - a hook that only sometimes runs is what Help used to be, and
    // it is what yew::functional::HookContext::assert_hook_context exists to
    // catch. Pressing Done tripped it: the config write it makes empties
    // `pages` and re-renders more than once in a row, which a single X press
    // never does, and it was the second early-return render that went red.
    let hits = if props.asked {
        help::search(&query)
    } else {
        Vec::new()
    };
    let current = hits.get((*hit).min(hits.len().saturating_sub(1))).copied();

    {
        let at = at.clone();

        use_effect_with(current, move |current| {
            if let Some(found) = *current {
                at.set(found.page);
            }
        });
    }

    let index = (!pages.is_empty()).then(|| (*at).min(pages.len() - 1));

    {
        let found = found.clone();

        use_effect_with((current, index), move |_| {
            if let Some(element) = found.cast::<web_sys::Element>() {
                let options = ScrollIntoViewOptions::new();
                options.set_block(ScrollLogicalPosition::Center);
                element.scroll_into_view_with_scroll_into_view_options(&options);
            }
        });
    }

    if (*closed && !props.asked) || pages.is_empty() {
        return Html::default();
    }

    let index = index.unwrap_or_default();
    let page = pages[index];

    let onclose = {
        let closed = closed.clone();
        let asked = props.onclose.clone();

        Callback::from(move |_: MouseEvent| {
            closed.set(true);
            asked.emit(());
        })
    };

    let ondone = {
        let global = global.clone();
        let config = props.config;
        let closed = closed.clone();
        let asked = props.onclose.clone();

        Callback::from(move |_: MouseEvent| {
            closed.set(true);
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

    let go = {
        let at = at.clone();
        let ids = pages.iter().map(|page| page.id.clone()).collect::<Vec<_>>();

        move |dest: &str| {
            help::page(dest)?;

            let to = ids.iter().position(|id| id == dest)?;
            let at = at.clone();
            Some(Callback::from(move |_: MouseEvent| at.set(to)))
        }
    };

    let links = markdown::Links {
        image: &help::image,
        go: &go,
        demo: &crate::components::demo,
    };

    let seen = Cell::new(0usize);

    let highlight = current
        .filter(|hit| hit.page == index)
        .map(|hit| markdown::Highlight {
            needle: query.trim(),
            at: hit.at,
            anchor: &found,
            seen: &seen,
        });

    let search = props.asked.then(|| {
        let jump = |to: usize| {
            let hit = hit.clone();
            Callback::from(move |_: MouseEvent| hit.set(to))
        };

        let oninput = {
            let query = query.clone();
            let hit = hit.clone();

            Callback::from(move |e: InputEvent| {
                let Some(field) = e.target_dyn_into::<HtmlInputElement>() else {
                    return;
                };

                hit.set(0);
                query.set(field.value());
            })
        };

        let onkeydown = {
            let hit = hit.clone();
            let total = hits.len();

            Callback::from(move |e: KeyboardEvent| {
                if e.key() != "Enter" || total == 0 {
                    return;
                }

                e.prevent_default();

                let at = (*hit + 1) % total;
                hit.set(at);
            })
        };

        let at = (*hit).min(hits.len().saturating_sub(1));

        let reading = (!hits.is_empty()).then(|| format!("{}/{}", at + 1, hits.len()));
        let empty = query.trim().is_empty();

        let onclear = {
            let query = query.clone();
            let hit = hit.clone();

            Callback::from(move |_: MouseEvent| {
                hit.set(0);
                query.set(String::new());
            })
        };

        html! {
            <help-search>
                <span class="segmented">
                    <input
                        type="search"
                        class="input-text fill"
                        data-test="help-search"
                        placeholder={l10n.text("help-search")}
                        title={l10n.text("help-search-hint")}
                        value={query.to_string()}
                        {oninput}
                        {onkeydown}
                    />

                    <button
                        type="button"
                        class={classes!("btn", empty.then_some("disabled"))}
                        data-test="help-search-clear"
                        disabled={empty}
                        onclick={onclear}
                        title={l10n.text("help-search-clear")}
                    >
                        <span class="icon backspace" />
                    </button>
                </span>

                <span class="columns">
                    <span class="segmented">
                        <span class="help-hits fill" data-test="help-hits">{reading}</span>

                        <button
                            type="button"
                            class={classes!("btn", hits.is_empty().then_some("disabled"))}
                            data-test="help-previous"
                            disabled={hits.is_empty()}
                            onclick={jump(at.checked_sub(1).unwrap_or(hits.len().saturating_sub(1)))}
                            title={l10n.text("help-previous")}
                        >
                            <span class="icon arrow-up" />
                        </button>

                        <button
                            type="button"
                            class={classes!("btn", hits.is_empty().then_some("disabled"))}
                            data-test="help-forward"
                            disabled={hits.is_empty()}
                            onclick={jump(if hits.is_empty() { 0 } else { (at + 1) % hits.len() })}
                            title={l10n.text("help-forward")}
                        >
                            <span class="icon arrow-down" />
                        </button>
                    </span>
                </span>
            </help-search>
        }
    });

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
                    <span
                        class={classes!("icon", "help-page-glyph", entry.kind.icon())}
                        aria-hidden="true"
                    />
                    <span class="fill">{entry.title.clone()}</span>
                </button>
            }
        });

        html! { <help-rail data-test="help-rail">{ for rows }</help-rail> }
    });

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
                    <span
                        class={classes!("icon", "help-header-glyph", page.kind.icon())}
                        aria-hidden="true"
                    />

                    <div class="rows fill">
                        <h2 data-test="help-title">{page.title.clone()}</h2>
                        <p class="form-hint">{l10n.text(page.kind.key())}</p>
                    </div>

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
                    if search.is_some() || rail.is_some() {
                        <help-nav>
                            {search}
                            {rail}
                        </help-nav>
                    }

                    <help-body data-test="help-body">
                        {markdown::render(&page.body, &links, highlight.as_ref())}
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
