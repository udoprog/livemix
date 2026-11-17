//! A press in a form that says whether something is on.

use yew::prelude::*;

use crate::class;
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
    pub(crate) control: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) controller: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) style: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) unreachable: bool,
    #[prop_or_default]
    pub(crate) aria_disabled: bool,
    #[prop_or_default]
    pub(crate) onclick: Option<Callback<MouseEvent>>,
    #[prop_or_default]
    pub(crate) oncontextmenu: Option<Callback<MouseEvent>>,
    pub(crate) children: Html,
}

/// It is a `<toggle>` rather than a button so its text sizes against the form
/// around it; the press, the focus stop and the keyboard activation a button
/// gave for free are supplied here instead. So is the inline, centred layout a
/// button gives its children for free. So is the word for being out of
/// play: an element of ours cannot carry `disabled`, so `disabled` says
/// `aria-disabled`, which is what a browser test can read.
///
/// A `packed` class packs one for standing in a toolbar: its own width
/// rather than a shared row, tighter than one standing in a form.
#[function_component(Toggle)]
pub(crate) fn toggle(props: &Props) -> Html {
    let live = !props.disabled;

    html! {
        <toggle
            ref={props.node_ref.clone()}
            class={classes!(
                props.class.clone(),
                props.active.then_some(class::ACTIVE),
                props.disabled.then_some(class::DISABLED),
            )}
            tabindex="0"
            data-test={props.test.clone()}
            data-output={props.output.clone()}
            data-control={props.control.clone()}
            data-controller={props.controller.clone()}
            data-unreachable={props.unreachable.then(|| said(true))}
            aria-disabled={(props.aria_disabled || props.disabled).then(|| said(true))}
            style={props.style.clone()}
            title={props.title.clone()}
            aria-pressed={props.pressed.map(said)}
            onclick={props.onclick.clone().filter(|_| live)}
            oncontextmenu={props.oncontextmenu.clone()}
            onkeydown={live.then(press)}
        >
            { props.children.clone() }
        </toggle>
    }
}
