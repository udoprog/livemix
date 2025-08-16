use yew::prelude::*;
use yew_router::prelude::*;

use crate::{Global, Route};

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct NavExtraProps;

#[function_component(NavExtra)]
pub(crate) fn nav_link(NavExtraProps: &NavExtraProps) -> Html {
    let route = use_route().unwrap_or(Route::Main);
    let global = use_context::<Global>().expect("missing global");

    match route {
        Route::Main | Route::Mix { .. } | Route::Ports { .. } | Route::Routing => {
            html!()
        }
        Route::PortRouting { direction, port_id } => {
            let text = if let Some(p) = global.ports(direction).borrow().get(&port_id) {
                format!("Routing for port: {}", p.name)
            } else {
                format!("Routing for port: {direction}/{port_id}")
            };

            html! {
                <section class="nav-item active">{text}</section>
            }
        }
        Route::NotFound => {
            html! {
                <section class="nav-item active">
                    {"Not Found"}
                </section>
            }
        }
    }
}
