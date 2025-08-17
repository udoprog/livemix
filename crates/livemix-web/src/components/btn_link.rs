use yew::prelude::*;
use yew_router::prelude::*;

use crate::Route;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct BtnLinkProps {
    pub(crate) to: Route,
    #[prop_or_default]
    pub(crate) children: Html,
    #[prop_or_default]
    pub(crate) class: Classes,
}

#[function_component(BtnLink)]
pub(crate) fn btn_link(props: &BtnLinkProps) -> Html {
    let to = props.to.clone();
    let children = props.children.clone();

    let navigator = use_navigator();

    let onclick = Callback::from({
        move |_| {
            if let Some(navigator) = &navigator {
                navigator.push(&to);
            }
        }
    });

    let mut class = props.class.clone();
    class.push("btn");

    html! {
        <section {onclick} {class}>{children}</section>
    }
}
