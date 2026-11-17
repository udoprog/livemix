//! A warning the page states above the fields it is about.

use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::ctx::use_ctx;
use crate::l10n::Phrases;
use crate::state::use_changes;
use crate::ui::Help;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) text: AttrValue,
    #[prop_or_default]
    pub(crate) detail: Option<AttrValue>,
    /// An icon standing before the text.
    #[prop_or_default]
    pub(crate) icon: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    /// Where the banner stands; `form-wide` for the whole width of a form,
    /// `app-notice` for a notice about the whole page.
    #[prop_or_default]
    pub(crate) class: Classes,
    /// The action that answers the warning, after the text.
    #[prop_or_default]
    pub(crate) children: Html,
}

/// **What a page warns about before anything under it makes sense**, and the
/// paragraph behind it. [`Note`]'s louder twin, said the same way and carrying
/// the same parts.
///
/// [`Note`]: crate::components::Note
#[function_component]
pub(crate) fn Banner(props: &Props) -> Html {
    html! {
        <div
            class={classes!(class::BANNER, class::BANNER_WARNING, props.class.clone())}
            data-test={props.test.clone()}
        >
            if let Some(icon) = &props.icon {
                <icon name={icon.clone()} class={classes!(class::BANNER_ICON, class::WARNING)} aria-hidden="true" />
            }
            <span class={class::BANNER_TEXT}>{props.text.clone()}</span>
            if let Some(detail) = &props.detail {
                <Help text={detail.clone()} />
            }
            {props.children.clone()}
        </div>
    }
}

/// The message a [`api::PersistProblem`] is read to a person as.
fn persist_words(problem: api::PersistProblem) -> &'static str {
    match problem {
        api::PersistProblem::Locked => "persist-locked",
        api::PersistProblem::Full => "persist-full",
        api::PersistProblem::Other => "persist-other",
    }
}

/// **Whether saving to the configuration database is currently failing**,
/// watched live so it appears without anyone opening a window to find it and
/// clears itself the moment a save gets through again. Floats as an app notice
/// over the workspace, since a save failing is not a fault of whichever window
/// happens to be open.
#[function_component]
pub(crate) fn PersistNotice() -> Html {
    let l10n = use_ctx::<Phrases>();
    let global = use_ctx::<Global>();

    use_changes(|on| global.on_persist(on));

    let Some(problem) = *global.persist_problem().borrow() else {
        return html! {};
    };

    let key = persist_words(problem);

    html! {
        <Banner
            class={class::APP_NOTICE}
            test="persist-problem"
            icon="exclamation-triangle"
            text={l10n.text(key)}
            detail={l10n.text(&format!("{key}-detail"))}
        />
    }
}
