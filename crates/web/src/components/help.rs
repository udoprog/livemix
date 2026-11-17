//! Everything livemix ships to be read, in one panel: the introduction it puts up
//! unasked, the notes it puts up when it has grown something worth pointing at,
//! and the manual behind both.

use std::cell::Cell;

use api::TutorialConfig;
use sockel::{Align, Gap, Justify, cluster, stack, use_width};
use web_sys::{HtmlInputElement, ScrollIntoViewOptions, ScrollLogicalPosition};
use yew::prelude::*;

use crate::class;
use crate::components::{Choice, PageMenu};
use crate::ctx::use_ctx;
use crate::help::{self, Page};
use crate::l10n::Phrases;
use crate::state::Global;
use crate::ui::{PortalHost, markdown};

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) config: TutorialConfig,
    pub(crate) asked: bool,
    pub(crate) onclose: Callback<()>,
    /// The page to turn to when asked for one, by its `id`.
    #[prop_or_default]
    pub(crate) start: Option<AttrValue>,
}

/// How wide the panel has to be before the rail stands open down its side.
/// Under this it folds back into one button over the page it is turning, which
/// is the whole width there is.
const STANDING_ABOVE: f64 = 44.0 * 16.0;

/// **The manual is read beside its rail, or over it.** Which one is a matter of
/// how much room the panel actually got, not of what asked for it: the same
/// pages, the same names, the same keys, standing where there is room for them
/// and folded into one button where there is not. The answers along the
/// bottom wrap onto a further line when they do not fit, since a squeezed
/// button cuts its own label off.
#[function_component]
pub(crate) fn Help(props: &Props) -> Html {
    let l10n = use_ctx::<Phrases>();
    let global = use_ctx::<Global>();
    let portal = use_ctx::<PortalHost>();

    let panel = use_node_ref();
    let standing = use_width(&panel) >= STANDING_ABOVE;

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

    {
        let at = at.clone();
        let start = props.asked.then(|| props.start.clone()).flatten();

        use_effect_with(start, move |start| {
            if let Some(found) = start.as_ref().and_then(|id| help::index_of(id)) {
                at.set(found);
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

        let reading = match hits.len() {
            0 => String::from("0/0"),
            total => format!("{}/{total}", at + 1),
        };
        let empty = query.trim().is_empty();

        let onclear = {
            let query = query.clone();
            let hit = hit.clone();

            Callback::from(move |_: MouseEvent| {
                hit.set(0);
                query.set(String::new());
            })
        };

        let walk = html! {
            <span class={class::SEGMENTED}>
                <span class={classes!(class::HELP_HITS, class::FILL)} data-test="help-hits">{reading}</span>

                <button
                    type="button"
                    class={classes!(sockel::class::BUTTON, sockel::class::ICON, hits.is_empty().then_some(class::DISABLED))}
                    data-test="help-previous"
                    disabled={hits.is_empty()}
                    onclick={jump(at.checked_sub(1).unwrap_or(hits.len().saturating_sub(1)))}
                    title={l10n.text("help-previous")}
                >
                    <icon name="arrow-up" />
                </button>

                <button
                    type="button"
                    class={classes!(sockel::class::BUTTON, sockel::class::ICON, hits.is_empty().then_some(class::DISABLED))}
                    data-test="help-forward"
                    disabled={hits.is_empty()}
                    onclick={jump(if hits.is_empty() { 0 } else { (at + 1) % hits.len() })}
                    title={l10n.text("help-forward")}
                >
                    <icon name="arrow-down" />
                </button>
            </span>
        };

        html! {
            <div class={classes!(stack(Gap::Snug), class::HELP_SEARCH)}>
                <span class={class::JOINED}>
                    <input
                        type="search"
                        class={classes!(class::INPUT_TEXT, class::SOFT_FIELD, class::FILL)}
                        data-test="help-search"
                        placeholder={l10n.text("help-search")}
                        title={l10n.text("help-search-hint")}
                        value={query.to_string()}
                        {oninput}
                        {onkeydown}
                    />

                    <button
                        type="button"
                        class={classes!(sockel::class::BUTTON, sockel::class::ICON, empty.then_some(class::DISABLED))}
                        data-test="help-search-clear"
                        disabled={empty}
                        onclick={onclear}
                        title={l10n.text("help-search-clear")}
                    >
                        <icon name="backspace" />
                    </button>
                </span>

                if !empty {
                    <div class={cluster(Gap::Normal, Justify::Start, Align::Center, false, false)}>{walk}</div>
                }
            </div>
        }
    });

    let rail = props.asked.then(|| {
        let options = pages
            .iter()
            .enumerate()
            .map(|(n, entry)| {
                Choice::new(n, entry.title.clone())
                    .key(entry.id.clone())
                    .glyph(html! {
                        <icon
                            name={entry.kind.icon()} class={class::MENU_GLYPH}
                            aria-hidden="true"
                        />
                    })
            })
            .collect::<Vec<_>>();

        let onchange = {
            let at = at.clone();
            Callback::from(move |to: usize| at.set(to))
        };

        html! {
            <PageMenu<usize>
                current={index}
                {options}
                {standing}
                prompt={l10n.text("help-page")}
                test="help-rail"
                {onchange}
            />
        }
    });

    let pager = (!props.asked && pages.len() > 1).then(|| {
        html! {
            <span class={class::SEGMENTED}>
                <button
                    type="button"
                    class={classes!(sockel::class::BUTTON, sockel::class::ICON, (index == 0).then_some(class::DISABLED))}
                    data-test="help-back"
                    disabled={index == 0}
                    onclick={turn(index.saturating_sub(1))}
                    title={l10n.text("help-back")}
                >
                    <icon name="arrow-left" />
                </button>

                <span class={class::HELP_POSITION} data-test="help-position">
                    {format!("{}/{}", index + 1, pages.len())}
                </span>

                <button
                    type="button"
                    class={classes!(sockel::class::BUTTON, sockel::class::ICON, (index + 1 == pages.len()).then_some(class::DISABLED))}
                    data-test="help-next"
                    disabled={index + 1 == pages.len()}
                    onclick={turn(index + 1)}
                    title={l10n.text("help-next")}
                >
                    <icon name="arrow-right" />
                </button>
            </span>
        }
    });

    let done = (!props.asked).then(|| {
        html! {
            <button type="button" class={sockel::class::BUTTON} data-test="help-done" onclick={ondone}>
                <icon name="check" />
                <span>{l10n.text("help-done")}</span>
            </button>
        }
    });

    portal.draw(html! {
        <help-overlay data-test="help" data-asked={props.asked.to_string()}>
            <div
                ref={panel.clone()}
                class={classes!(stack(Gap::Tight), class::HELP_PANEL, props.asked.then_some(class::HELP_MANUAL))}
            >
                <div class={cluster(Gap::Medium, Justify::Start, Align::Center, false, false)}>
                    <icon
                        name={page.kind.icon()} class={class::HELP_HEADER_GLYPH}
                        aria-hidden="true"
                    />

                    <div class={classes!(stack(Gap::Tight), class::FILL)}>
                        <h2 class={class::HELP_TITLE} data-test="help-title">{page.title.clone()}</h2>
                        <p class={class::HELP_KIND}>{l10n.text(page.kind.key())}</p>
                    </div>

                    <button
                        type="button"
                        class={classes!(sockel::class::BUTTON, sockel::class::ICON)}
                        data-test="help-close"
                        onclick={onclose.clone()}
                        title={l10n.text("dismiss")}
                    >
                        <icon name="x-mark" />
                    </button>
                </div>

                <div class={classes!(cluster(Gap::Normal, Justify::Start, Align::Stretch, false, false), class::HELP_CONTENT, (!standing).then_some(class::FOLDED))}>
                    if search.is_some() || rail.is_some() {
                        <div class={classes!(stack(Gap::Tight), class::HELP_NAV)}>
                            {search}
                            {rail}
                        </div>
                    }

                    <help-body data-test="help-body">
                        {markdown::render(&page.body, &links, highlight.as_ref())}
                    </help-body>
                </div>

                <div class={sockel::action_row(false, false)}>
                    {pager}

                    <span class={class::FILL} />

                    {done}

                    <button
                        type="button"
                        class={classes!(sockel::class::BUTTON, sockel::class::PRIMARY, class::SOFT_FIELD)}
                        data-test="help-later"
                        onclick={onclose}
                    >
                        <span>{l10n.text("help-later")}</span>
                    </button>
                </div>
            </div>
        </help-overlay>
    })
}
