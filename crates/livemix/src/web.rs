use std::net::SocketAddr;
use std::pin::pin;

use anyhow::Result;
use axum::Router;
use axum::extract::ws::WebSocket;
use axum::extract::{ConnectInfo, State, WebSocketUpgrade};
use axum::response::Response;
use axum::routing::any;
use musli_web::api::Endpoint;
use musli_web::axum08;
use musli_web::ws;
use protocol::consts::Direction;
use tokio::net::TcpListener;
use tracing::Instrument;

use crate::{Shared, SharedClient};

/// Set up the server that interacts with livemix.
pub async fn serve(shared: Shared) -> Result<()> {
    let app = Router::new().route("/ws", any(handler).with_state(shared));
    let listener = TcpListener::bind("0.0.0.0:3000").await?;

    tracing::info!("Listening on {}", listener.local_addr()?);

    let service = app.into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, service).await?;
    Ok(())
}

async fn handler(
    ws: WebSocketUpgrade,
    State(shared): State<Shared>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
) -> Response {
    async fn run(socket: WebSocket, client: SharedClient) -> Result<()> {
        let mut server = pin!(axum08::server(
            socket,
            MyHandler {
                client: client.clone()
            }
        ));

        server.as_mut().broadcast(api::StateBody::Connected).await?;

        if let Some(state) = client.state() {
            let input_ports = state.input_ports().to_vec();
            let output_ports = state.output_ports().to_vec();

            for port in input_ports {
                server
                    .as_mut()
                    .broadcast(api::StateBody::AddPort(api::AddPortRequest {
                        direction: api::Direction::Input,
                        name: &port.name,
                    }))
                    .await?;
            }

            for port in output_ports {
                server
                    .as_mut()
                    .broadcast(api::StateBody::AddPort(api::AddPortRequest {
                        direction: api::Direction::Output,
                        name: &port.name,
                    }))
                    .await?;
            }

            for (port_id, volume) in state.volumes() {
                server
                    .as_mut()
                    .broadcast(api::StateBody::SetVolume(api::SetVolumeRequest {
                        port_id,
                        volume,
                    }))
                    .await?;
            }
        }

        server.as_mut().broadcast(api::StateBody::Started).await?;

        loop {
            tokio::select! {
                () = client.notified() => {
                    for port in client.volumes() {
                        let Some(volume) = client.volume(port) else {
                            continue;
                        };

                        server.as_mut().broadcast(api::StateBody::SetVolume(api::SetVolumeRequest { port_id: port, volume })).await?;
                    }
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
        let client = shared.client();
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
            api::SetVolume::KIND => {
                let Some(volume) = incoming.read::<api::SetVolumeRequest>() else {
                    return Ok(());
                };

                self.client.set_volume(volume.port_id, volume.volume);
                outgoing.write(api::SetVolumeResponse);
            }
            api::AddPort::KIND => {
                let Some(request) = incoming.read::<api::AddPortRequest>() else {
                    return Ok(());
                };

                let direction = match request.direction {
                    api::Direction::Input => Direction::INPUT,
                    api::Direction::Output => Direction::OUTPUT,
                };

                self.client.add_port(direction, request.name);
                outgoing.write(api::AddPortResponse);
            }
            _ => {}
        }

        Ok(())
    }
}
