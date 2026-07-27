//! A styled pressable, kept because what it looks like is worth sharing — not
//! because of where it goes.
//!
//! This was a router link: a `to: Route` that pushed an address. There is no
//! router any more, so what it takes is the press itself, and the caller decides
//! which window it opens.

use yew::prelude::*;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct PortLinkProps {
    pub(crate) onclick: Callback<()>,
    #[prop_or_default]
    pub(crate) children: Html,
    #[prop_or_default]
    pub(crate) title: AttrValue,
    #[prop_or_default]
    pub(crate) class: Classes,
    #[prop_or_default]
    pub(crate) style: AttrValue,
}

#[function_component]
pub(crate) fn PortLink(props: &PortLinkProps) -> Html {
    let onclick = props.onclick.reform(|_: MouseEvent| ());

    let mut class = props.class.clone();
    class.push("clickable");

    html! {
        <port {onclick} {class} style={&props.style} title={props.title.clone()}>
            {props.children.clone()}
        </port>
    }
}
