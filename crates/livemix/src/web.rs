use std::net::SocketAddr;
use std::pin::{Pin, pin};

use anyhow::{Context, Result, anyhow};
use axum::Router;
use axum::extract::ws::WebSocket;
use axum::extract::{ConnectInfo, State, WebSocketUpgrade};
use axum::response::Response;
use axum::routing::any;
use musli_web::api::Endpoint;
use musli_web::axum08;
use musli_web::ws;
use tokio::net::TcpListener;
use tower_http::cors::{AllowMethods, AllowOrigin, CorsLayer};
use tracing::Instrument;

use crate::shared::ClientEvent;
use crate::{Shared, SharedClient};

pub(crate) fn common_routes(router: Router, shared: Shared) -> Router {
    router.route("/ws", any(handler).with_state(shared))
}

/// Set up the server that interacts with livemix.
pub async fn serve(shared: Shared, bind: &str) -> Result<()> {
    let listener = TcpListener::bind(bind)
        .await
        .with_context(|| anyhow!("Binding {bind}"))?;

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
    async fn server_updates(
        mut server: Pin<&mut ws::Server<axum08::AxumServer, impl ws::Handler>>,
        client: &SharedClient,
    ) -> Result<()> {
        let shared = client.shared();

        let mut events = Vec::new();

        while let Some(ev) = client.next() {
            match ev {
                ClientEvent::PortUpdated(direction, port_id) => {
                    let ports = shared.shared_ports();

                    let Some(p) = ports.get(direction, port_id) else {
                        continue;
                    };

                    events.push(api::Event::PortUpdated(api::PortUpdatedEvent {
                        direction,
                        port_id,
                        order: p.order,
                        name: p.name.clone(),
                        channel: p.channel,
                        gain: p.gain,
                        mute: p.mute,
                        solo: p.solo,
                    }));
                }
                ClientEvent::BusPortUpdated(bus_id, port_id) => {
                    let ports = shared.shared_buses();

                    let Some(p) = ports.get(&bus_id).and_then(|b| b.ports.get(&port_id)) else {
                        continue;
                    };

                    events.push(api::Event::BusPortStateUpdated(
                        api::BusPortStateUpdatedEvent {
                            bus_id,
                            port_id,
                            gain: p.gain,
                            mute: p.mute,
                            solo: p.solo,
                        },
                    ));
                }
                ClientEvent::PortRemoved(direction, port_id) => {
                    events.push(api::Event::PortRemoved(api::PortRemovedEvent {
                        direction,
                        port_id,
                    }));
                }
                ClientEvent::BusUpdated(bus_id) => {
                    let buses = shared.shared_buses();

                    let Some(bus) = buses.get(&bus_id) else {
                        continue;
                    };

                    events.push(api::Event::BusUpdated(api::BusUpdatedEvent {
                        bus_id,
                        order: bus.order,
                        name: bus.name.clone(),
                        gain: bus.gain,
                    }));
                }
                ClientEvent::BusRemoved(bus_id) => {
                    events.push(api::Event::BusRemoved(api::BusRemovedEvent { bus_id }));
                }
                ClientEvent::LinkAdded(bus_id, from, to) => {
                    events.push(api::Event::LinkAdded(api::LinkAddedEvent {
                        bus_id,
                        from,
                        to,
                    }));
                }
                ClientEvent::LinkRemoved(bus_id, from, to) => {
                    events.push(api::Event::LinkRemoved(api::LinkRemovedEvent {
                        bus_id,
                        from,
                        to,
                    }));
                }
                ClientEvent::PortsReordered(direction) => {
                    let ports = shared.shared_ports();

                    events.push(api::Event::PortsOrdered(api::PortsOrderedEvent {
                        direction,
                        orders: ports
                            .direction(direction)
                            .values()
                            .map(|p| (p.id, p.order))
                            .collect(),
                    }));
                }
                ClientEvent::BusesReordered => {
                    let buses = shared.shared_buses();

                    events.push(api::Event::BusesOrdered(api::BusesOrderedEvent {
                        orders: buses.values().map(|b| (b.id, b.order)).collect(),
                    }));
                }
            }
        }

        for ev in events {
            server.as_mut().broadcast(ev).await?;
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
        server.as_mut().broadcast(api::Event::Connected).await?;
        server_updates(server.as_mut(), &client).await?;
        server.as_mut().broadcast(api::Event::Started).await?;

        let mut input_samples = Vec::new();
        let mut output_samples = Vec::new();
        let mut buses_samples = Vec::new();

        loop {
            tokio::select! {
                () = client.notified() => {
                    server_updates(server.as_mut(), &client).await?;
                }
                _ = client.samples_notified() => {
                    input_samples.clear();
                    output_samples.clear();
                    buses_samples.clear();

                    client.take_samples(&mut input_samples, &mut output_samples, &mut buses_samples);

                    server.as_mut().broadcast(api::SamplesBody {
                        input_samples: input_samples.clone(),
                        output_samples: output_samples.clone(),
                        buses_samples: buses_samples.clone(),
                    }).await?;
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
    type Error = anyhow::Error;

    async fn handle(
        &mut self,
        kind: &str,
        incoming: &mut ws::Incoming<'_>,
        outgoing: &mut ws::Outgoing<'_>,
    ) -> Result<(), Self::Error> {
        match kind {
            api::AddPort::KIND => {
                let Some(request) = incoming.read::<api::AddPortRequest>() else {
                    return Ok(());
                };

                self.client
                    .add_port(request.direction, request.name, request.channel);
                outgoing.write(api::Empty);
            }
            api::EditPort::KIND => {
                let Some(request) = incoming.read::<api::EditPortRequest>() else {
                    return Ok(());
                };

                self.client.edit_port(
                    request.direction,
                    request.port_id,
                    request.name,
                    request.channel,
                );

                outgoing.write(api::Empty);
            }
            api::RemovePort::KIND => {
                let Some(request) = incoming.read::<api::RemovePortRequest>() else {
                    return Ok(());
                };

                self.client.remove_port(request.direction, request.port_id);
                outgoing.write(api::Empty);
            }
            api::ReorderPort::KIND => {
                let Some(request) = incoming.read::<api::ReorderPortRequest>() else {
                    return Ok(());
                };

                self.client
                    .reorder_port(request.direction, request.port_id, request.delta);
                outgoing.write(api::Empty);
            }
            api::AddBus::KIND => {
                let Some(request) = incoming.read::<api::AddBusRequest>() else {
                    return Ok(());
                };

                self.client.add_bus(request.name);
                outgoing.write(api::Empty);
            }
            api::EditBus::KIND => {
                let Some(request) = incoming.read::<api::EditBusRequest>() else {
                    return Ok(());
                };

                self.client.edit_bus(request.bus_id, request.name);
                outgoing.write(api::Empty);
            }
            api::RemoveBus::KIND => {
                let Some(request) = incoming.read::<api::RemoveBusRequest>() else {
                    return Ok(());
                };

                self.client.remove_bus(request.bus_id);
                outgoing.write(api::Empty);
            }
            api::ReorderBus::KIND => {
                let Some(request) = incoming.read::<api::ReorderBusRequest>() else {
                    return Ok(());
                };

                self.client.reorder_bus(request.bus_id, request.delta);
                outgoing.write(api::Empty);
            }
            api::SetPortState::KIND => {
                let Some(request) = incoming.read::<api::SetPortStateRequest>() else {
                    return Ok(());
                };

                self.client
                    .edit_port_state(request.direction, request.port_id, move |p| {
                        p.gain = request.gain;
                        p.mute = request.mute;
                        p.solo = request.solo;
                    });

                outgoing.write(api::Empty);
            }
            api::SetBusPortState::KIND => {
                let Some(request) = incoming.read::<api::SetBusPortStateRequest>() else {
                    return Ok(());
                };

                self.client
                    .edit_bus_port_state(request.bus_id, request.port_id, move |p| {
                        p.gain = request.gain;
                        p.mute = request.mute;
                        p.solo = request.solo;
                    });

                outgoing.write(api::Empty);
            }
            api::AddLink::KIND => {
                let Some(request) = incoming.read::<api::AddLinkRequest>() else {
                    return Ok(());
                };

                self.client
                    .add_link(request.bus_id, request.from, request.to);
                outgoing.write(api::Empty);
            }
            api::RemoveLink::KIND => {
                let Some(request) = incoming.read::<api::RemoveLinkRequest>() else {
                    return Ok(());
                };

                self.client
                    .remove_link(request.bus_id, request.from, request.to);
                outgoing.write(api::Empty);
            }
            _ => {}
        }

        Ok(())
    }
}
