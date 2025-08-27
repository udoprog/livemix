use std::net::SocketAddr;
use std::pin::{Pin, pin};

use anyhow::Result;
use axum::Router;
use axum::extract::ws::WebSocket;
use axum::extract::{ConnectInfo, State, WebSocketUpgrade};
use axum::response::Response;
use axum::routing::any;
use musli_web::api::Endpoint;
use musli_web::axum08;
use musli_web::ws;
use tokio::net::TcpListener;
use tokio::time::{self, Duration};
use tower_http::cors::{AllowMethods, AllowOrigin, CorsLayer};
use tracing::Instrument;

use crate::shared::ClientEvent;
use crate::{Shared, SharedClient};

pub(crate) fn common_routes(router: Router, shared: Shared) -> Router {
    router.route("/ws", any(handler).with_state(shared))
}

/// Set up the server that interacts with livemix.
pub async fn serve(shared: Shared, listener: TcpListener) -> Result<()> {
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::any())
        .allow_methods(AllowMethods::any());

    let router = crate::bundle::router(shared).layer(cors);

    tracing::info!("Listening on http://{}", listener.local_addr()?);

    let service = router.into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, service).await?;
    Ok(())
}

async fn handler(
    ws: WebSocketUpgrade,
    State(shared): State<Shared>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
) -> Response {
    fn server_updates(
        mut server: Pin<&mut ws::Server<axum08::AxumServer, impl ws::Handler>>,
        client: &SharedClient,
    ) -> Result<()> {
        let shared = client.shared();

        while let Some(ev) = client.next() {
            match ev {
                ClientEvent::PortUpdated(port_id) => {
                    let ports = shared.shared_ports();

                    let Some(p) = ports.get(port_id) else {
                        continue;
                    };

                    server
                        .as_mut()
                        .broadcast(api::Event::PortUpdated(api::PortUpdatedEvent {
                            direction: p.direction,
                            port_id,
                            order: p.order,
                            name: p.name.clone(),
                            channel: p.channel,
                            color: p.color,
                            gain: p.state.gain,
                            mute: p.state.mute,
                            solo: p.state.solo,
                        }))?;
                }
                ClientEvent::PortRemoved(port_id) => {
                    server
                        .as_mut()
                        .broadcast(api::Event::PortRemoved(api::PortRemovedEvent { port_id }))?;
                }
                ClientEvent::BusUpdated(bus_id) => {
                    let buses = shared.shared_buses();

                    let Some(bus) = buses.get(&bus_id) else {
                        continue;
                    };

                    server
                        .as_mut()
                        .broadcast(api::Event::BusUpdated(api::BusUpdatedEvent {
                            bus_id,
                            order: bus.order,
                            name: bus.name.clone(),
                            gain: bus.gain,
                        }))?;
                }
                ClientEvent::BusRemoved(bus_id) => {
                    server
                        .as_mut()
                        .broadcast(api::Event::BusRemoved(api::BusRemovedEvent { bus_id }))?;
                }
                ClientEvent::LinkUpdated(bus_id, link) => {
                    let ports = shared.shared_buses();

                    let Some(p) = ports.get(&bus_id).and_then(|b| b.links.get(&link)) else {
                        continue;
                    };

                    server
                        .as_mut()
                        .broadcast(api::Event::LinkUpdated(api::LinkUpdatedEvent {
                            bus_id,
                            link,
                            enabled: p.enabled,
                            gain: p.state.gain,
                            mute: p.state.mute,
                            solo: p.state.solo,
                        }))?;
                }
                ClientEvent::PortsReordered => {
                    let ports = shared.ports().lock();

                    server.as_mut().broadcast(api::Event::PortsOrdered(
                        api::PortsOrderedEvent {
                            orders: ports.values().map(|p| (p.id, p.order)).collect(),
                        },
                    ))?;
                }
                ClientEvent::BusesReordered => {
                    let buses = shared.shared_buses();

                    server.as_mut().broadcast(api::Event::BusesOrdered(
                        api::BusesOrderedEvent {
                            orders: buses.values().map(|b| (b.id, b.order)).collect(),
                        },
                    ))?;
                }
                ClientEvent::ControlTargetAssigned(group_id, target) => {
                    server.as_mut().broadcast(api::Event::ControlGroupUpdated(
                        api::ControlGroupUpdatedEvent {
                            group_id,
                            target,
                            action: api::ControlGroupAction::Assign,
                        },
                    ))?;
                }
                ClientEvent::ControlTargetUnassigned(group_id, target) => {
                    server.as_mut().broadcast(api::Event::ControlGroupUpdated(
                        api::ControlGroupUpdatedEvent {
                            group_id,
                            target,
                            action: api::ControlGroupAction::Unassign,
                        },
                    ))?;
                }
                ClientEvent::ControlTargetRemoved(target) => {
                    server.as_mut().broadcast(api::Event::ControlTargetRemoved(
                        api::ControlTargetRemovedEvent { target },
                    ))?;
                }
            }
        }

        Ok(())
    }

    async fn run(socket: WebSocket, client: SharedClient) -> Result<()> {
        let mut server = pin!(axum08::server(
            socket,
            MyHandler {
                client: client.clone()
            }
        ));

        client.initialize();
        server.as_mut().broadcast(api::Event::Connected)?;
        server_updates(server.as_mut(), &client)?;
        server.as_mut().broadcast(api::Event::Started)?;

        let mut port_samples = Vec::new();
        let mut bus_samples = Vec::new();
        let mut timings = time::interval(Duration::from_secs(1));

        loop {
            tokio::select! {
                () = client.notified() => {
                    server_updates(server.as_mut(), &client)?;
                }
                _ = timings.tick() => {
                    let t = client.shared().get_timings();

                    server.as_mut().broadcast(api::Event::TimingsUpdated(api::TimingsEvent {
                        sum: t.sum,
                        count: t.count,
                        min: t.min,
                        max: t.max,
                    }))?;
                }
                _ = client.samples_notified() => {
                    port_samples.clear();
                    bus_samples.clear();

                    client.take_samples(&mut port_samples, &mut bus_samples);

                    server.as_mut().broadcast(api::SamplesBody {
                        port_samples: port_samples.clone(),
                        bus_samples: bus_samples.clone(),
                    })?;
                }
                result = server.as_mut().run() => {
                    result?;
                    break;
                }
            }
        }

        Ok(())
    }

    ws.on_upgrade(move |socket: WebSocket| {
        let client = shared.notify_client();
        let span = tracing::info_span!("websocket", ?addr, client.index = client.index());

        let future = async move {
            tracing::info!("Connection open");

            if let Err(error) = run(socket, client).await {
                tracing::error!("Failed to broadcast volume update: {error}");

                let mut source = error.source();

                while let Some(e) = source.take() {
                    tracing::error!("Caused by: {e}");
                    source = e.source();
                }
            };

            tracing::info!("Connection closed");
        };

        future.instrument(span)
    })
}

struct MyHandler {
    client: SharedClient,
}

impl ws::Handler for MyHandler {
    type Response = Result<bool, anyhow::Error>;

    async fn handle(
        &mut self,
        kind: &str,
        incoming: &mut ws::Incoming<'_>,
        outgoing: &mut ws::Outgoing<'_>,
    ) -> Self::Response {
        match kind {
            api::AddPort::KIND => {
                let Some(request) = incoming.read::<api::AddPortRequest>() else {
                    return Ok(false);
                };

                self.client.shared().add_port(
                    request.direction,
                    request.name,
                    request.channel,
                    request.color,
                );
                outgoing.write(api::Empty);
            }
            api::UpdatePort::KIND => {
                let Some(request) = incoming.read::<api::UpdatePortRequest>() else {
                    return Ok(false);
                };

                self.client.shared().update_port(request.port_id, |port| {
                    let mut changed = false;

                    if port.name != request.name {
                        port.name = request.name.to_owned();
                        changed = true;
                    }

                    if port.channel != request.channel {
                        port.channel = request.channel;
                        changed = true;
                    }

                    if port.color != request.color {
                        port.color = request.color;
                        changed = true;
                    }

                    changed
                });

                outgoing.write(api::Empty);
            }
            api::RemovePort::KIND => {
                let Some(request) = incoming.read::<api::RemovePortRequest>() else {
                    return Ok(false);
                };

                self.client.shared().remove_port(request.port_id);
                outgoing.write(api::Empty);
            }
            api::ReorderPort::KIND => {
                let Some(request) = incoming.read::<api::ReorderPortRequest>() else {
                    return Ok(false);
                };

                self.client
                    .shared()
                    .reorder_port(request.port_id, request.delta);
                outgoing.write(api::Empty);
            }
            api::AddBus::KIND => {
                let Some(request) = incoming.read::<api::AddBusRequest>() else {
                    return Ok(false);
                };

                self.client.shared().add_bus(request.name);
                outgoing.write(api::Empty);
            }
            api::UpdateBus::KIND => {
                let Some(request) = incoming.read::<api::UpdateBusRequest>() else {
                    return Ok(false);
                };

                self.client.shared().edit_bus(request.bus_id, request.name);
                outgoing.write(api::Empty);
            }
            api::RemoveBus::KIND => {
                let Some(request) = incoming.read::<api::RemoveBusRequest>() else {
                    return Ok(false);
                };

                self.client.shared().remove_bus(request.bus_id);
                outgoing.write(api::Empty);
            }
            api::ReorderBus::KIND => {
                let Some(request) = incoming.read::<api::ReorderBusRequest>() else {
                    return Ok(false);
                };

                self.client
                    .shared()
                    .reorder_bus(request.bus_id, request.delta);
                outgoing.write(api::Empty);
            }
            api::UpdateState::KIND => {
                let Some(request) = incoming.read::<api::UpdateStateRequest>() else {
                    return Ok(false);
                };

                self.client
                    .shared()
                    .update_state(request.target, move |state| {
                        state.gain = request.gain;
                        state.mute = request.mute;
                        state.solo = request.solo;
                    });

                outgoing.write(api::Empty);
            }
            api::EnableLink::KIND => {
                let Some(request) = incoming.read::<api::EnableLinkRequest>() else {
                    return Ok(false);
                };

                self.client
                    .shared()
                    .update_link(request.bus_id, request.link, move |p| {
                        p.enabled = request.enabled;
                    });

                outgoing.write(api::Empty);
            }
            api::CreateControlGroup::KIND => {
                let Some(request) = incoming.read::<api::CreateControlGroupRequest>() else {
                    return Ok(false);
                };

                self.client.shared().create_control_group(request.target);
                outgoing.write(api::Empty);
            }
            api::UpdateControlGroup::KIND => {
                let Some(request) = incoming.read::<api::UpdateControlGroupRequest>() else {
                    return Ok(false);
                };

                match request.action {
                    api::ControlGroupAction::Assign => {
                        self.client
                            .shared()
                            .assign_to_control_group(request.group_id, request.target);
                    }
                    api::ControlGroupAction::Unassign => {
                        self.client
                            .shared()
                            .unassign_from_control_group(request.group_id, request.target);
                    }
                }

                outgoing.write(api::Empty);
            }
            api::RemoveControlGroup::KIND => {
                let Some(request) = incoming.read::<api::RemoveControlGroupRequest>() else {
                    return Ok(false);
                };

                self.client
                    .shared()
                    .remove_from_all_control_groups(request.target);

                outgoing.write(api::Empty);
            }
            _ => {
                return Ok(false);
            }
        }

        Ok(true)
    }
}
