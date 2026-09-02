//! A row in a menu. It is a `<menu-item>` rather than a button so that its text
//! sizes against the menu around it, which means the press, the focus stop and
//! the keyboard activation a button gave for free are given here instead.

use wasm_bindgen::JsCast;
use web_sys::HtmlElement;
use yew::prelude::*;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) node_ref: NodeRef,
    #[prop_or_default]
    pub(crate) class: Classes,
    #[prop_or_default]
    pub(crate) active: bool,
    #[prop_or_default]
    pub(crate) danger: bool,
    #[prop_or_default]
    pub(crate) disabled: bool,
    #[prop_or_default]
    pub(crate) lead: bool,
    #[prop_or_default]
    pub(crate) opens: bool,
    #[prop_or_default]
    pub(crate) pressed: Option<bool>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) style: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) kind: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) port: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) address: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) shape: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) choice: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) onclick: Callback<MouseEvent>,
    pub(crate) children: Html,
}

#[function_component(MenuItem)]
pub(crate) fn menu_item(props: &Props) -> Html {
    let live = !props.disabled;

    html! {
        <menu-item
            ref={props.node_ref.clone()}
            class={classes!(
                props.class.clone(),
                props.lead.then_some("menu-lead"),
                props.active.then_some("active"),
                props.danger.then_some("danger"),
                props.disabled.then_some("disabled"),
            )}
            tabindex="0"
            data-test={props.test.clone()}
            data-kind={props.kind.clone()}
            data-port={props.port.clone()}
            data-address={props.address.clone()}
            data-shape={props.shape.clone()}
            data-choice={props.choice.clone()}
            title={props.title.clone()}
            style={props.style.clone()}
            aria-pressed={props.pressed.map(said)}
            aria-haspopup={props.opens.then_some(AttrValue::from("menu"))}
            onclick={live.then(|| props.onclick.clone())}
            onkeydown={live.then(press)}
        >
            { props.children.clone() }
        </menu-item>
    }
}

/// Enter or space over a focused row presses it, which is the half of a button
/// that a plain element does not come with.
fn press() -> Callback<KeyboardEvent> {
    Callback::from(|e: KeyboardEvent| {
        if !matches!(e.key().as_str(), "Enter" | " ") {
            return;
        }

        let Some(row) = e
            .target()
            .and_then(|target| target.dyn_into::<HtmlElement>().ok())
        else {
            return;
        };

        e.prevent_default();
        row.click();
    })
}

fn said(on: bool) -> AttrValue {
    AttrValue::from(if on { "true" } else { "false" })
}
