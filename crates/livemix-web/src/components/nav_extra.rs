use std::rc::Rc;

use yew::prelude::*;
use yew_router::prelude::*;

use crate::{Route, State};

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct NavExtraProps;

#[function_component(NavExtra)]
pub(crate) fn nav_link(NavExtraProps: &NavExtraProps) -> Html {
    let route = use_route().unwrap_or(Route::Main);
    let state = use_context::<Rc<State>>().expect("missing state");

    match route {
        Route::Main | Route::Inputs | Route::Outputs => {
            html!()
        }
        Route::PortRouting { direction, port } => {
            let text = if let Some(p) = state.ports(direction).borrow().get(port) {
                format!("Routing for Port: {} ({direction}/{port})", p.name)
            } else {
                format!("Routing for Port: {direction}/{port}")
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
