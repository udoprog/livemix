use yew::prelude::*;
use yew_router::prelude::*;

use crate::{Global, Route};

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct NavExtraProps;

#[function_component(NavExtra)]
pub(crate) fn nav_link(NavExtraProps: &NavExtraProps) -> Html {
    let route = use_route().unwrap_or(Route::Mix);
    let global = use_context::<Global>().expect("missing global");

    match route {
        Route::Mix { .. }
        | Route::MixBus { .. }
        | Route::Ports { .. }
        | Route::Buses { .. }
        | Route::Routing { .. }
        | Route::GraphInputs { .. }
        | Route::GraphOutputs { .. } => {
            html!()
        }
        Route::PortRouting { direction, port_id } => {
            let text = if let Some(p) = global.ports().borrow().get(&port_id) {
                format!("Routing for {} port: {}", direction.port_name(), p.name)
            } else {
                format!(
                    "Routing for {} port: {direction}/{{{port_id}}}",
                    direction.port_name()
                )
            };

            html! {
                <section class="nav-item nav-extra pad-sm active">{text}</section>
            }
        }
        Route::BusRouting { bus_id } => {
            let text = if let Some(b) = global.buses().borrow().get(&bus_id) {
                format!("Routing for bus: {}", b.name)
            } else {
                format!("Routing for bus: {{{bus_id}}}")
            };

            html! {
                <section class="nav-item nav-extra pad-sm active">{text}</section>
            }
        }
        Route::NotFound => {
            html! {
                <section class="nav-item nav-extra pad-sm text-danger active">{"Not Found"}</section>
            }
        }
    }
}
