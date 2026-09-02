//! A press in a form that says whether something is on.

use yew::prelude::*;

use crate::ui::{press, said};

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) node_ref: NodeRef,
    #[prop_or_default]
    pub(crate) class: Classes,
    #[prop_or_default]
    pub(crate) active: bool,
    #[prop_or_default]
    pub(crate) disabled: bool,
    #[prop_or_default]
    pub(crate) pressed: Option<bool>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) output: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) onclick: Callback<MouseEvent>,
    pub(crate) children: Html,
}

/// It is a `<toggle>` rather than a button so its text sizes against the form
/// around it; the press, the focus stop and the keyboard activation a button
/// gave for free are supplied here instead.
#[function_component(Toggle)]
pub(crate) fn toggle(props: &Props) -> Html {
    let live = !props.disabled;

    html! {
        <toggle
            ref={props.node_ref.clone()}
            class={classes!(
                props.class.clone(),
                props.active.then_some("active"),
                props.disabled.then_some("disabled"),
            )}
            tabindex="0"
            data-test={props.test.clone()}
            data-output={props.output.clone()}
            title={props.title.clone()}
            aria-pressed={props.pressed.map(said)}
            onclick={live.then(|| props.onclick.clone())}
            onkeydown={live.then(press)}
        >
            { props.children.clone() }
        </toggle>
    }
}
