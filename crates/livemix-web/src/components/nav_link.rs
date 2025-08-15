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
    let route = use_route().unwrap_or(Route::Main);

    let onclick = Callback::from({
        move |_| {
            if let Some(navigator) = &navigator {
                navigator.push(&to);
            }
        }
    });

    html! {
        <section {onclick} class={classes!("nav-item", (route == props.to).then_some("active"))}>
            {children}
        </section>
    }
}
