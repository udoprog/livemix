use yew::prelude::*;
use yew_router::prelude::*;

use crate::Route;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct NavLinkProps {
    pub(crate) to: Route,
    #[prop_or_default]
    pub(crate) children: Html,
}

#[function_component(NavLink)]
pub(crate) fn nav_link(props: &NavLinkProps) -> Html {
    let to = props.to.clone();
    let children = props.children.clone();

    let navigator = use_navigator();
    let route = use_route().unwrap_or(Route::Mix);

    let onclick = Callback::from({
        move |_| {
            if let Some(navigator) = &navigator {
                navigator.push(&to);
            }
        }
    });

    html! {
        <section {onclick} class={classes!("nav-item", "pad-sm", (route == props.to).then_some("active"))}>
            {children}
        </section>
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct BtnLinkProps {
    pub(crate) to: Route,
    #[prop_or_default]
    pub(crate) children: Html,
    #[prop_or_default]
    pub(crate) class: Classes,
    #[prop_or_default]
    pub(crate) title: Option<String>,
}

#[function_component(ButtonLink)]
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
        <section {onclick} {class} title={props.title.clone()}>{children}</section>
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct TextLinkProps {
    pub(crate) to: Route,
    #[prop_or_default]
    pub(crate) children: Html,
    #[prop_or_default]
    pub(crate) title: Option<String>,
    #[prop_or_default]
    pub(crate) class: Classes,
    #[prop_or_default]
    pub(crate) style: Option<String>,
}

#[function_component(TextLink)]
pub(crate) fn text_link(props: &TextLinkProps) -> Html {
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
    class.push("link");

    let style = props.style.clone();

    html! {
        <span {onclick} {class} {style} title={props.title.clone()}>{children}</span>
    }
}
