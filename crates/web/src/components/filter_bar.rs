//! What a view is narrowed to, and the way out of it. Stands at the top of the
//! page it narrows.

use api::Style;
use yew::prelude::*;

use crate::components::Panel;
use crate::ctx::use_ctx;
use crate::l10n::Phrases;

/// One thing a view is narrowed to, wearing the colour that thing is drawn with
/// everywhere else.
pub(crate) fn chip(name: impl Into<AttrValue>, style: Style, test: impl Into<AttrValue>) -> Html {
    let name = name.into();

    html! {
        <span
            class="entity-tag"
            style={style.port_style()}
            data-test={test.into()}
            title={name.clone()}
        >
            {name}
        </span>
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// What the view is narrowed *by*, said ahead of the chips naming it.
    pub(crate) label: AttrValue,
    /// The ground the bar stands on: `pill` in a form, plain where it wants its
    /// own ground rather than the page's.
    #[prop_or_default]
    pub(crate) panel: Panel,
    /// Where the bar stands: `form-wide` in a form.
    #[prop_or_default]
    pub(crate) class: Classes,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) label_test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) clear_test: Option<AttrValue>,
    /// Presses the view offers only while it is narrowed, welded to the way
    /// out rather than standing in the phrase.
    #[prop_or_default]
    pub(crate) actions: Option<Html>,
    pub(crate) onclear: Callback<()>,
    /// What the view is narrowed *to*: [`chip`], or anything else that names a
    /// thing inline.
    pub(crate) children: Html,
}

/// **What a view is narrowed to, and the one press that gives it back.** The
/// label and the chips beside it read as a single phrase, so the bar is a
/// sentence and not a row of controls; the way out stands apart from that
/// sentence, at the end, where every page that narrows puts it.
#[function_component]
pub(crate) fn FilterBar(props: &Props) -> Html {
    let l10n = use_ctx::<Phrases>();

    let onclick = props.onclear.reform(|_: MouseEvent| ());

    html! {
        <div
            class={classes!(props.panel.line().classes(), props.class.clone())}
            data-test={props.test.clone()}
        >
            <span class="phrase">
                <span data-test={props.label_test.clone()}>
                    {props.label.clone()}
                </span>

                {props.children.clone()}
            </span>

            <span class="actions">
                {props.actions.clone()}

                <button
                    type="button"
                    class="btn filter-bar-clear"
                    data-test={props.clear_test.clone()}
                    title={l10n.text("window-clear-filter")}
                    {onclick}
                >
                    <icon name="backspace" aria-hidden="true" />
                </button>
            </span>
        </div>
    }
}
