use std::error::Error;
use std::net::SocketAddr;
use std::pin::pin;

use anyhow::Result;
use axum::Router;
use axum::extract::ws::WebSocket;
use axum::extract::{ConnectInfo, State, WebSocketUpgrade};
use axum::response::Response;
use axum::routing::any;
use client::PortId;
use musli_web::api::Endpoint;
use musli_web::axum08;
use musli_web::ws;
use protocol::consts::Direction;
use tokio::net::TcpListener;
use tracing::Instrument;

use crate::Shared;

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
    ws.on_upgrade(move |socket: WebSocket| {
        let span = tracing::info_span!("websocket", ?addr);

        let future = async move {
            tracing::info!("Connection established");

            let server = pin!(axum08::server(socket, MyHandler { shared }));

            if let Err(error) = server.run().await {
                tracing::error!("WebSocket server error: {error}");

                let mut source = error.source();

                while let Some(e) = source.take() {
                    tracing::error!("Caused by: {e}");
                    source = e.source();
                }
            }
        };

        future.instrument(span)
    })
}

struct MyHandler {
    shared: Shared,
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

                self.shared.set_volume(
                    Direction::OUTPUT,
                    PortId::new(volume.port_id),
                    volume.volume,
                );

                outgoing.write(api::Empty);
            }
            _ => {}
        }

        Ok(())
    }
}
