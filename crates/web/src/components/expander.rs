//! A section that says what it holds while it is shut, and holds it when it is
//! opened.

use yew::prelude::*;

use crate::l10n::L10n;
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
    let l10n = use_context::<L10n>().expect("missing l10n");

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

    // Only while it is shut. Open, the headline is restated by the detail under
    // it, and the same figure twice on two lines reads as two figures.
    let summary = (!props.open).then(|| {
        html! { <span class="expander-summary">{props.summary.clone()}</span> }
    });

    html! {
        <div class={classes!("expander", props.open.then_some("open"))}>
            <div class="expander-head" data-test={props.test.clone()}>
                <span class="expander-title">
                    {props.title.clone()}
                    {help}
                </span>

                {summary}
                {props.actions.clone()}

                <button
                    type="button"
                    class="btn expander-toggle"
                    aria-expanded={props.open.to_string()}
                    data-test={toggle_test}
                    title={l10n.text(if props.open {
                        "expander-close"
                    } else {
                        "expander-open"
                    })}
                    {onclick}
                >
                    <span class={classes!(
                        "icon",
                        if props.open { "x-mark" } else { "ellipsis-horizontal" },
                    )} />
                </button>
            </div>

            if props.open {
                <div class="expander-body">{props.children.clone()}</div>
            }
        </div>
    }
}
