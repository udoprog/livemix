//! A section that says what it holds while it is shut, and holds it when it is
//! opened.

use crate::class;
use crate::components::SectionHead;
use yew::prelude::*;

use crate::ctx::use_ctx;
use crate::l10n::Phrases;
use crate::ui::Help;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) title: AttrValue,
    #[prop_or_default]
    pub(crate) help: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) summary: Html,
    #[prop_or_default]
    pub(crate) actions: Html,
    pub(crate) open: bool,
    pub(crate) ontoggle: Callback<bool>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) children: Html,
}

#[function_component]
pub(crate) fn Expander(props: &Props) -> Html {
    let l10n = use_ctx::<Phrases>();

    let onclick = {
        let ontoggle = props.ontoggle.clone();
        let open = props.open;
        Callback::from(move |_: MouseEvent| ontoggle.emit(!open))
    };

    let toggle_test = props
        .test
        .as_ref()
        .map(|test| AttrValue::from(format!("{test}-toggle")));

    let help = props.help.clone().map(|text| html! { <Help {text} /> });

    let toggle = html! {
        <button
            type="button"
            class={classes!(plinth::class::BUTTON, class::EXPANDER_TOGGLE, plinth::class::QUIET)}
            aria-expanded={props.open.to_string()}
            data-test={toggle_test}
            title={l10n.text(if props.open {
                "expander-close"
            } else {
                "expander-open"
            })}
            {onclick}
        >
            <icon
                name={if props.open { "chevron-down" } else { "chevron-right" }}
                class={class::EXPANDER_TOGGLE_ICON}
            />
        </button>
    };

    let head = SectionHead {
        title: html! { <>{props.title.clone()}{help}</> },
        detail: (!props.open).then(|| props.summary.clone()),
        actions: html! { <>{props.actions.clone()}{toggle}</> },
        test: props.test.clone(),
        inset: false,
    };

    html! {
        <div class={classes!(class::EXPANDER, props.open.then_some("open"))}>
            {head.render()}

            if props.open {
                <div class={class::EXPANDER_BODY}>{props.children.clone()}</div>
            }
        </div>
    }
}
