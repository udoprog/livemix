use yew::prelude::*;
use yew_router::prelude::*;

use crate::l10n::{L10n, args};
use crate::state::use_changes;
use crate::{Global, Route};

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct NavExtraProps;

#[function_component(NavExtra)]
pub(crate) fn nav_link(NavExtraProps: &NavExtraProps) -> Html {
    let route = use_route().unwrap_or(Route::Mix);
    let global = use_context::<Global>().expect("missing global");

    // Only the strips: this is a breadcrumb naming the port or bus being
    // routed, and nothing else in the model can change what it says.
    use_changes(|on| global.on_ports(on));
    use_changes(|on| global.on_buses(on));
    let l10n = use_context::<L10n>().expect("missing l10n");

    match route {
        Route::Mix { .. }
        | Route::MixBus { .. }
        | Route::Routing { .. }
        | Route::GraphInputs { .. }
        | Route::GraphOutputs { .. } => {
            html!()
        }
        Route::PortRouting { direction, port_id } => {
            let name = match global.ports().borrow().get(&port_id) {
                Some(p) => p.name.clone(),
                None => format!("{direction}/{{{port_id}}}"),
            };

            let text = l10n.msg(
                "nav-port-routing",
                &args([
                    ("direction", direction.port_name()),
                    ("name", name.as_str()),
                ]),
            );

            html! {
                <section class="nav-item nav-extra active">{text}</section>
            }
        }
        Route::BusRouting { bus_id } => {
            let name = match global.buses().borrow().get(&bus_id) {
                Some(b) => b.name.clone(),
                None => format!("{{{bus_id}}}"),
            };

            let text = l10n.msg("nav-bus-routing", &args([("name", name.as_str())]));

            html! {
                <section class="nav-item nav-extra active">{text}</section>
            }
        }
        Route::NotFound => {
            html! {
                <section class="nav-item nav-extra text-danger active">
                    {l10n.text("nav-not-found")}
                </section>
            }
        }
    }
}
