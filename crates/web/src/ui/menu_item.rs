//! A row in a menu: sockel's `MenuItem`, with the app's `data-*` attributes and
//! row modifiers. sockel puts the children in its text and label spans, so
//! they get a flex row of their own (`.livemix-menu-line`) for the glyph, the
//! fill and a trailing mark.

use yew::prelude::*;

use crate::class;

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
    pub(crate) busy: bool,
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
    pub(crate) label: Option<AttrValue>,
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
    let attributes = [
        ("aria-label", &props.label),
        ("data-kind", &props.kind),
        ("data-port", &props.port),
        ("data-address", &props.address),
        ("data-shape", &props.shape),
        ("data-choice", &props.choice),
    ]
    .into_iter()
    .filter_map(|(name, value)| Some((name, value.clone()?)))
    .collect::<Vec<_>>();

    html! {
        <sockel::MenuItem
            node_ref={props.node_ref.clone()}
            class={classes!(
                props.class.clone(),
                props.lead.then_some(class::MENU_LEAD),
                props.active.then_some(class::ACTIVE),
            )}
            testid={props.test.clone()}
            title={props.title.clone()}
            danger={props.danger}
            disabled={props.disabled}
            busy={props.busy}
            pressed={props.pressed}
            haspopup={props.opens.then_some(AttrValue::from("menu"))}
            data={attributes}
            onclick={props.onclick.clone()}
        >
            <span class={class::MENU_LINE}>{ props.children.clone() }</span>
        </sockel::MenuItem>
    }
}
