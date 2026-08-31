use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use axum::Router;
use axum::extract::ws::WebSocket;
use axum::extract::{ConnectInfo, State, WebSocketUpgrade};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use axum::serve::ListenerExt;
use musli_web::api::ChannelId;
use musli_web::axum08;
use musli_web::ws;
use tokio::net::TcpListener;
use tokio::time::{self, Duration};
use tower_http::cors::{AllowMethods, AllowOrigin, CorsLayer};
use tracing::Instrument;

use crate::shared::{self, ClientEvent};
use crate::{Shared, SharedClient, SpectraFrame};

// The listening socket, moved without disturbing anybody already connected.
mod moving;

/// What a websocket is served from: the mixer's own state, and the things
/// alongside it which are not part of the model everyone is sharing.
#[derive(Clone)]
pub(crate) struct WebState {
    shared: Shared,
    autostart: Option<Arc<autostart::Autostart>>,
    bound: Arc<Bound>,
    stopping: crate::application::Stopping,
    peaks: Arc<crate::tracks::peaks::Cache>,
    channels: ws::Channels,
    closed: tokio::sync::watch::Receiver<bool>,
    engine: Arc<crate::network::Engine>,
    taking: crate::network::Offer,
}

/// What a peer socket is served from. The mixer's state and the one signal that
/// says this server is stopping, and deliberately nothing else this state holds:
/// there is nothing else on it a peer has any business reaching.
#[derive(Clone)]
pub(crate) struct PeerState {
    pub(crate) shared: Shared,
    pub(crate) engine: Arc<crate::network::Engine>,
    pub(crate) taking: crate::network::Offer,
    pub(crate) closed: tokio::sync::watch::Receiver<bool>,
}

pub(crate) fn common_routes(router: Router, state: WebState) -> Router {
    router
        .route("/ws", any(handler).with_state(state.clone()))
        // Where another livemix arrives, speaking a protocol of its own. It
        // carries the mixer's state and nothing else this state holds, because
        // there is nothing else on it a peer has any business reaching: see
        // `crate::peer`.
        .route(
            "/peer",
            any(crate::peer::handler).with_state(PeerState {
                shared: state.shared.clone(),
                engine: state.engine.clone(),
                taking: state.taking.clone(),
                closed: state.closed.clone(),
            }),
        )
        // Export is a *response*, which is the whole reason it is not a message
        // like everything else here: a browser saves what a navigation returns,
        // and a bounce is minutes of audio that has no business travelling down
        // the path the faders use.
        .route(
            "/tracks/export",
            axum::routing::get(export).with_state(state.clone()),
        )
        // And the way back in, a request body for the reason the export is a
        // response: a WAV is megabytes, and the socket the faders are on is no
        // place for it. The body limit is lifted because the default two megabytes
        // is about eleven seconds of stereo audio.
        .route(
            "/tracks/import",
            axum::routing::post(import)
                .layer(axum::extract::DefaultBodyLimit::disable())
                .with_state(state),
        )
}

/// What an import was aimed at: a lane, and a place on the timeline.
struct Import {
    track: Option<api::TrackId>,
    at: u64,
}

impl Import {
    fn parse(query: Option<&str>) -> Self {
        let mut import = Import { track: None, at: 0 };

        for pair in query.unwrap_or_default().split('&') {
            let Some((key, value)) = pair.split_once('=') else {
                continue;
            };

            match key {
                "track" => import.track = value.parse::<api::TrackId>().ok(),
                "at" => import.at = value.parse::<u64>().unwrap_or(0),
                _ => {}
            }
        }

        import
    }
}

/// Take a WAV into a lane.
async fn import(
    State(state): State<WebState>,
    uri: axum::http::Uri,
    body: axum::body::Bytes,
) -> Response {
    use axum::http::StatusCode;

    let import = Import::parse(uri.query());

    let Some(track_id) = import.track else {
        return (StatusCode::BAD_REQUEST, "no lane named").into_response();
    };

    let shared = state.shared.clone();
    let files = shared.shared().track_files();

    if files.is_unset() {
        return (StatusCode::CONFLICT, "nowhere to keep recordings").into_response();
    }

    // Drawn before the rows exist, because the file is named after it and the
    // file goes down first.
    let recording_id = api::RecordingId::random();
    let started = crate::tracks::file::now_millis();
    let stem = crate::tracks::file::stem(started, recording_id);

    let written = blocking::spawn("track-import", move || {
        crate::tracks::import::store(&files, &stem, &body)
    })
    .await;

    let imported = match written {
        Ok(Ok(imported)) => imported,
        Ok(Err(error)) => {
            tracing::warn!(?error, "Could not import a take");
            return (StatusCode::BAD_REQUEST, "not a readable wav").into_response();
        }
        Err(error) => {
            tracing::error!(?error, "Could not import a take");
            return (StatusCode::INTERNAL_SERVER_ERROR, "import failed").into_response();
        }
    };

    let state = shared.shared();

    // A lane that has gone while the file was being written is not an error
    // worth a stack trace, but the audio is now on the disk with nothing naming
    // it — which `tracks::store::reap` will collect, exactly as it does for a
    // take whose last snippet was removed.
    if state
        .import_recording(recording_id, track_id, import.at, &imported, started)
        .is_none()
    {
        return (StatusCode::NOT_FOUND, "no such lane").into_response();
    }

    StatusCode::NO_CONTENT.into_response()
}

/// What an export was asked for: whole lanes, individual takes, or both.
#[derive(Default)]
struct Export {
    tracks: Vec<api::TrackId>,
    snippets: Vec<api::SnippetId>,
}

impl Export {
    /// Read the two lists out of a raw query string.
    fn parse(query: Option<&str>) -> Self {
        let mut export = Export::default();

        for pair in query.unwrap_or_default().split('&') {
            let Some((key, value)) = pair.split_once('=') else {
                continue;
            };

            match key {
                "track" => export.tracks.extend(value.parse::<api::TrackId>().ok()),
                "snippet" => export.snippets.extend(value.parse::<api::SnippetId>().ok()),
                _ => {}
            }
        }

        export
    }

    fn is_empty(&self) -> bool {
        self.tracks.is_empty() && self.snippets.is_empty()
    }
}

/// Render the selected tracks and hand them back.
async fn export(State(state): State<WebState>, uri: axum::http::Uri) -> Response {
    use axum::http::{StatusCode, header};

    let query = Export::parse(uri.query());

    if query.is_empty() {
        return (StatusCode::BAD_REQUEST, "nothing named").into_response();
    }

    let shared = state.shared.clone();

    let rendered = match blocking::spawn("track-export", move || {
        let mut rendered = Vec::new();

        // Lanes first and takes after, so a mixed selection comes down in the
        // order the window reads in rather than in the order the query happened
        // to be built.
        for track_id in query.tracks {
            if let Some(file) = crate::tracks::export::render(&shared, track_id)? {
                rendered.push(file);
            }
        }

        for snippet_id in query.snippets {
            if let Some(file) = crate::tracks::export::take(&shared, snippet_id)? {
                rendered.push(file);
            }
        }

        anyhow::Ok(rendered)
    })
    .await
    {
        Ok(Ok(rendered)) => rendered,
        // A render that failed, and a task that panicked or was cancelled. Both
        // are the same answer to whoever asked: there is no file.
        Ok(Err(error)) => {
            tracing::error!("Export failed: {error}");
            return (StatusCode::INTERNAL_SERVER_ERROR, "export failed").into_response();
        }
        Err(error) => {
            tracing::error!("Export failed: {error}");
            return (StatusCode::INTERNAL_SERVER_ERROR, "export failed").into_response();
        }
    };

    // A selection whose every track is empty is not an error, it is nothing to
    // save. Answered as such rather than as a zip holding no entries, which
    // downloads and then opens to nothing.
    if rendered.is_empty() {
        return (StatusCode::NO_CONTENT, "nothing recorded").into_response();
    }

    // Moved out rather than cloned. A rendered take is the largest thing livemix
    // ever holds, and an hour of one is hundreds of megabytes; copying it to
    // answer with it is that figure twice for no reason. The same reasoning as
    // `export::zip`, which consumes its inputs.
    let mut rendered = rendered;

    if rendered.len() == 1 {
        let first = rendered.pop().expect("one rendered take");

        return (
            [
                (header::CONTENT_TYPE, String::from("audio/wav")),
                (
                    header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{}\"", first.name),
                ),
            ],
            first.bytes,
        )
            .into_response();
    }

    match crate::tracks::export::zip(rendered) {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, String::from("application/zip")),
                (
                    header::CONTENT_DISPOSITION,
                    String::from("attachment; filename=\"tracks.zip\""),
                ),
            ],
            bytes,
        )
            .into_response(),
        Err(error) => {
            tracing::error!("Export failed: {error}");
            (StatusCode::INTERNAL_SERVER_ERROR, "export failed").into_response()
        }
    }
}

/// Where this process is listening, and what it was told to listen on.
#[derive(Debug, Default, Clone)]
pub struct Launched {
    pub bind: Option<api::Bind>,
    pub satellite: bool,
}

struct Bound {
    bound: tokio::sync::watch::Receiver<moving::Serving>,
    launched: Option<api::Bind>,
    satellite: bool,
}

/// Says, once it is dropped, that this server is going away.
struct Closing(tokio::sync::watch::Sender<bool>);

impl Drop for Closing {
    fn drop(&mut self) {
        let _ = self.0.send(true);
    }
}

/// Set up the server that interacts with livemix.
pub async fn serve(
    shared: Shared,
    engine: Arc<crate::network::Engine>,
    taking: crate::network::Offer,
    autostart: Option<Arc<autostart::Autostart>>,
    launched: Launched,
    stopping: crate::application::Stopping,
    serve_dir: Option<PathBuf>,
    listener: TcpListener,
) -> Result<()> {
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::any())
        .allow_methods(AllowMethods::any());

    // Where the socket is now, published by whoever moves it. Seeded from the
    // one this process was handed, which is already bound and listening.
    let (serving, listening) = tokio::sync::watch::channel(moving::Serving {
        address: listener.local_addr()?.to_string(),
        // What this process was launched from is what is in force until
        // something moves it, which is the same thing `launched` says and the
        // last moment the two agree.
        bind: launched.bind.clone(),
    });

    // Kept back before the state takes it, for the task that watches the stored
    // address on the listener's behalf.
    let moved = shared.clone();

    let bound = Arc::new(Bound {
        bound: listening,
        launched: launched.bind,
        satellite: launched.satellite,
    });

    let (closing, closed) = tokio::sync::watch::channel(false);
    let _closing = Closing(closing);

    let router = common_routes(
        Router::new(),
        WebState {
            shared,
            engine,
            taking,
            autostart,
            closed,
            bound: bound.clone(),
            stopping,
            peaks: Arc::default(),
            channels: ws::Channels::default(),
        },
    );

    // With `--features bundle` the compiled web frontend is embedded and served,
    // so the binary ships as a single self-contained server. Without it (the
    // development default) only `/ws` is served; `trunk serve` provides the
    // frontend and proxies `/ws` here.
    #[cfg(feature = "bundle")]
    let router = router.fallback(axum::routing::get(crate::bundle::handler));

    // `--serve` wins over the embedded copy where there is one, because the
    // reason to pass it is that what was compiled in is not what is wanted. Said
    // after the bundle's own fallback rather than in an `else`, so the two
    // routes read in the order they take precedence in.
    let router = match serve_dir {
        Some(root) => {
            tracing::info!(root = %root.display(), "Serving frontend from disk");

            router.fallback(axum::routing::get(move |uri| {
                crate::serve_dir::handler(root.clone(), uri)
            }))
        }
        None => router,
    };

    let router = router.layer(cors);

    // Worth a line of its own and worth it at `info`: with no stored address
    // livemix listens on a port the operating system picked, so this is the only
    // place the number is written down. Everything else that knows it (the
    // tray menu, the desktop entry, the activation service) opens it for you
    // rather than telling you what it is.
    tracing::info!("Listening on http://{}", bound.bound.borrow().address);

    // Every connection told not to wait: Nagle holds a small write back until the
    // last is acknowledged, and a delayed acknowledgement is tens of milliseconds.
    // Measured at forty milliseconds across a loopback link, and two hundred
    // microseconds with this. The socket moves and the server does not — its
    // graceful shutdown cannot stop accepting without ending every open websocket,
    // so the address is moved underneath it; see `web::moving`.
    let (asked, wanted) = tokio::sync::watch::channel(None);

    let _wanted = moving::watch_wanted(moved, asked);

    let listener = moving::Moving::new(listener, wanted, serving);

    let listener = listener.tap_io(|stream| {
        if let Err(error) = stream.set_nodelay(true) {
            // Not fatal: a connection that waits is slower and works, and a
            // server that would not start for it would be worse than the delay.
            tracing::debug!(?error, "Could not turn off Nagle for a connection");
        }
    });

    let service = router.into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, service).await?;
    Ok(())
}

/// The socket, bound to the origin of the change currently being reported.
struct Reporting<'a> {
    server: &'a mut ws::Server<axum08::AxumServer, MyHandler>,
    origin: ChannelId,
}

impl Reporting<'_> {
    /// Report a change, attributed to whoever asked for it.
    #[inline]
    fn broadcast<T>(&mut self, event: T) -> Result<(), ws::Error>
    where
        T: musli_web::api::Event,
    {
        self.server.broadcast_in(event, self.origin)
    }

    /// The socket itself, for the one thing the drain does that is not a report
    /// of a change: putting this client into a session states what that session
    /// is showing, and the client it is stated to is waiting to be told.
    #[inline]
    fn socket(&mut self) -> &mut ws::Server<axum08::AxumServer, MyHandler> {
        &mut *self.server
    }
}

async fn handler(
    ws: WebSocketUpgrade,
    State(WebState {
        shared,
        autostart,
        // Neither of these is the browser socket's. It does not need the closing
        // signal — a page goes when the server it was served from does, so there
        // is nobody left to tell — and it has no business reaching what a link
        // carries.
        closed: _,
        engine: _,
        // This one it does need, and only to *report*: which port is actually
        // being taken on is half of what tells a settings page that its own row
        // has been applied. See `api::ServerEvent::datagrams`.
        taking,
        bound,
        stopping,
        peaks,
        channels,
    }): State<WebState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
) -> Response {
    fn server_updates(
        server: &mut ws::Server<axum08::AxumServer, MyHandler>,
        client: &SharedClient,
    ) -> Result<()> {
        let shared = client.shared();

        while let Some((origin, ev)) = client.next() {
            // Everything the drain reports is a change somebody may have asked
            // for, so it all leaves carrying the channel it came from. Bound to
            // the socket rather than passed per call so that no arm can report a
            // change as if livemix had decided it by itself.
            let server = &mut Reporting {
                server: &mut *server,
                origin,
            };

            match ev {
                ClientEvent::ConfigChanged(key) => {
                    let config = shared.config().lock();

                    if let Some(payload) = config.get(&key) {
                        server.broadcast(config_event(
                            key,
                            payload.clone(),
                            api::ConfigScope::Global,
                        ))?;
                    }
                }
                ClientEvent::ConfigRemoved(key) => {
                    server.broadcast(api::StateEvent::ConfigRemoved(api::ConfigRemovedEvent {
                        key,
                        scope: api::ConfigScope::Global,
                    }))?;
                }
                // Only of interest to a client looking through that session,
                // exactly as the write is.
                ClientEvent::SessionSettingRemoved(session_id, key) => {
                    if client.session() != Some(session_id) {
                        continue;
                    }

                    server.broadcast(api::StateEvent::ConfigRemoved(api::ConfigRemovedEvent {
                        key,
                        scope: api::ConfigScope::Session,
                    }))?;
                }
                ClientEvent::SessionUpdated(session_id) => {
                    let sessions = shared.sessions().lock();

                    let Some(session) = sessions.get(&session_id) else {
                        continue;
                    };

                    server.broadcast(api::StateEvent::SessionUpdated(
                        api::SessionUpdatedEvent { session_id },
                    ))?;

                    // A session arrives as its identifier and then its
                    // configuration, in that order, exactly as a port does.
                    for field in api::ConfigField::SESSION {
                        if let Some(value) = session.config(field) {
                            server.broadcast(session_config_event(session_id, field, value))?;
                        }
                    }
                }
                ClientEvent::SessionConfigChanged(session_id, key) => {
                    let sessions = shared.sessions().lock();

                    let Some(value) = sessions.get(&session_id).and_then(|s| {
                        api::ConfigField::from_key(&key).and_then(|field| s.config(field))
                    }) else {
                        continue;
                    };

                    server.broadcast(api::StateEvent::SessionConfigUpdated(
                        api::SessionConfigUpdatedEvent {
                            session_id,
                            key,
                            value,
                        },
                    ))?;
                }
                ClientEvent::SessionRemoved(session_id) => {
                    server.broadcast(api::StateEvent::SessionRemoved(
                        api::SessionRemovedEvent { session_id },
                    ))?;

                    // Whoever was looking through the session that has just
                    // gone has to be looking somewhere, so they land on the one
                    // session that is always there.
                    if client.session() == Some(session_id) {
                        join_session(server.socket(), client, api::SessionId::DEFAULT)?;
                    }
                }
                ClientEvent::SessionSettingChanged(session_id, key) => {
                    // What a session is showing is only of interest to a client
                    // that is in it; everyone else is looking at their own.
                    if client.session() != Some(session_id) {
                        continue;
                    }

                    let payload = shared
                        .session_config()
                        .lock()
                        .get(&session_id)
                        .and_then(|settings| settings.get(&key))
                        .cloned();

                    if let Some(payload) = payload {
                        server.broadcast(config_event(key, payload, api::ConfigScope::Session))?;
                    }
                }
                ClientEvent::SessionPresenceChanged => {
                    server.broadcast(api::StateEvent::SessionsPresence(
                        api::SessionsPresenceEvent {
                            counts: shared.session_presence(),
                        },
                    ))?;
                }
                // Nothing is broadcast: a panic changes no state, so there is
                // nothing for a browser to redraw. What it does is done by the
                // audio thread, and the only evidence of it is a synth going
                // quiet.
                ClientEvent::MidiPanic => {}
                // Broadcast rather than answered, so a second browser draws the
                // control as waiting too: the arming lives on the server so every
                // controller reads one answer. Every link at once rather than the one
                // that moved, since a page listing four reads them together.
                ClientEvent::PeersChanged => {
                    server.broadcast(api::StateEvent::Peers(api::PeersEvent {
                        peers: shared.peer_states(),
                    }))?;
                }
                ClientEvent::MidiLearnChanged => {
                    server.broadcast(api::StateEvent::MidiLearn(api::MidiLearnEvent {
                        control: shared.midi_learning(),
                    }))?;
                }
                ClientEvent::JoinSession(session_id) => {
                    join_session(server.socket(), client, session_id)?;
                }
                ClientEvent::PortUpdated(port_id) => {
                    let ports = shared.shared_ports();

                    let Some(p) = ports.get(port_id) else {
                        continue;
                    };

                    server.broadcast(port_event(port_id, p))?;

                    // A port arrives as its columns and then its configuration,
                    // in that order, so a value never lands for a port the
                    // receiver has not been told about.
                    for field in api::ConfigField::PORT {
                        if let Some(value) = p.config(field) {
                            server.broadcast(port_config_event(port_id, field, value))?;
                        }
                    }
                }
                ClientEvent::PortConfigChanged(port_id, key) => {
                    let ports = shared.shared_ports();

                    let Some(value) = ports
                        .get(port_id)
                        .and_then(|p| api::ConfigField::from_key(&key).and_then(|f| p.config(f)))
                    else {
                        continue;
                    };

                    server.broadcast(api::StateEvent::PortConfigUpdated(
                        api::PortConfigUpdatedEvent {
                            port_id,
                            key,
                            value,
                        },
                    ))?;
                }
                ClientEvent::BusConfigChanged(bus_id, key) => {
                    let buses = shared.shared_buses();

                    let Some(value) = buses
                        .get(&bus_id)
                        .and_then(|b| api::ConfigField::from_key(&key).and_then(|f| b.config(f)))
                    else {
                        continue;
                    };

                    server.broadcast(api::StateEvent::BusConfigUpdated(
                        api::BusConfigUpdatedEvent { bus_id, key, value },
                    ))?;
                }
                ClientEvent::PortRemoved(port_id) => {
                    server.broadcast(api::StateEvent::PortRemoved(api::PortRemovedEvent {
                        port_id,
                    }))?;
                }
                ClientEvent::BusUpdated(bus_id) => {
                    let buses = shared.shared_buses();

                    let Some(bus) = buses.get(&bus_id) else {
                        continue;
                    };

                    server.broadcast(bus_event(bus_id, bus))?;

                    for field in api::ConfigField::BUS {
                        if let Some(value) = bus.config(field) {
                            server.broadcast(bus_config_event(bus_id, field, value))?;
                        }
                    }
                }
                ClientEvent::BusRemoved(bus_id) => {
                    server
                        .broadcast(api::StateEvent::BusRemoved(api::BusRemovedEvent { bus_id }))?;
                }
                ClientEvent::BusInputUpdated(bus_id, from_port) => {
                    let buses = shared.shared_buses();

                    let Some(bi) = buses.get(&bus_id).and_then(|b| b.inputs.get(&from_port)) else {
                        continue;
                    };

                    server.broadcast(bus_input_event(bus_id, from_port, bi))?;
                }
                ClientEvent::BusOutputUpdated(bus_id, to_port) => {
                    let buses = shared.shared_buses();

                    let Some(bo) = buses.get(&bus_id).and_then(|b| b.outputs.get(&to_port)) else {
                        continue;
                    };

                    server.broadcast(bus_output_event(bus_id, to_port, bo))?;
                }
                ClientEvent::PortOutputUpdated(from_port, to_port) => {
                    let ports = shared.ports().lock();

                    let Some(&output) = ports.get(&from_port).and_then(|p| p.outputs.get(&to_port))
                    else {
                        continue;
                    };

                    server.broadcast(port_output_event(from_port, to_port, output))?;
                }
                ClientEvent::PortsReordered => {
                    let ports = shared.ports().lock();

                    server.broadcast(api::StateEvent::PortsOrdered(api::PortsOrderedEvent {
                        orders: ports.values().map(|p| (p.id, p.order)).collect(),
                    }))?;
                }
                ClientEvent::BusesReordered => {
                    let buses = shared.shared_buses();

                    server.broadcast(api::StateEvent::BusesOrdered(api::BusesOrderedEvent {
                        orders: buses.values().map(|b| (b.id, b.order)).collect(),
                    }))?;
                }
                ClientEvent::DcaUpdated(dca_id) => {
                    let dcas = shared.dcas().lock();

                    let Some(dca) = dcas.get(&dca_id) else {
                        continue;
                    };

                    server.broadcast(dca_event(dca_id, dca))?;

                    for field in api::ConfigField::DCA {
                        if let Some(value) = dca.config(field) {
                            server.broadcast(dca_config_event(dca_id, field, value))?;
                        }
                    }
                }
                ClientEvent::DcaConfigChanged(dca_id, key) => {
                    let dcas = shared.dcas().lock();

                    let Some(value) = dcas
                        .get(&dca_id)
                        .and_then(|d| api::ConfigField::from_key(&key).and_then(|f| d.config(f)))
                    else {
                        continue;
                    };

                    server.broadcast(api::StateEvent::DcaConfigUpdated(
                        api::DcaConfigUpdatedEvent { dca_id, key, value },
                    ))?;
                }
                ClientEvent::DcaRemoved(dca_id) => {
                    server
                        .broadcast(api::StateEvent::DcaRemoved(api::DcaRemovedEvent { dca_id }))?;
                }
                ClientEvent::DcasReordered => {
                    let dcas = shared.dcas().lock();

                    server.broadcast(api::StateEvent::DcasOrdered(api::DcasOrderedEvent {
                        orders: dcas.values().map(|d| (d.id, d.order)).collect(),
                    }))?;
                }
                ClientEvent::DcaAssigned(dca_id, target, assigned) => {
                    server.broadcast(api::StateEvent::DcaAssigned(api::DcaAssignedEvent {
                        dca_id,
                        target,
                        assigned,
                    }))?;
                }
                ClientEvent::TrackUpdated(track_id) => {
                    let tracks = shared.tracks().lock();

                    let Some(track) = tracks.get(&track_id) else {
                        continue;
                    };

                    server.broadcast(track_event(track_id, track))?;

                    for field in api::ConfigField::TRACK {
                        if let Some(value) = track.config(field) {
                            server.broadcast(track_config_event(track_id, field, value))?;
                        }
                    }
                }
                ClientEvent::TrackConfigChanged(track_id, key) => {
                    let tracks = shared.tracks().lock();

                    let Some(value) = tracks
                        .get(&track_id)
                        .and_then(|t| api::ConfigField::from_key(&key).and_then(|f| t.config(f)))
                    else {
                        continue;
                    };

                    server.broadcast(api::StateEvent::TrackConfigUpdated(
                        api::TrackConfigUpdatedEvent {
                            track_id,
                            key,
                            value,
                        },
                    ))?;
                }
                ClientEvent::TrackRemoved(track_id) => {
                    server.broadcast(api::StateEvent::TrackRemoved(api::TrackRemovedEvent {
                        track_id,
                    }))?;
                }
                ClientEvent::TracksReordered => {
                    let tracks = shared.tracks().lock();

                    server.broadcast(api::StateEvent::TracksOrdered(api::TracksOrderedEvent {
                        orders: tracks.values().map(|t| (t.id, t.order)).collect(),
                    }))?;
                }
                ClientEvent::SnippetUpdated(snippet_id) => {
                    let tracks = shared.tracks().lock();

                    // Found by walking the lanes, which is where takes live; see
                    // `SharedState::track_of` for why there is no index the
                    // other way.
                    let Some((track_id, snippet)) = tracks
                        .values()
                        .find_map(|t| t.snippets.get(&snippet_id).map(|s| (t.id, s)))
                    else {
                        continue;
                    };

                    server.broadcast(snippet_event(track_id, snippet))?;
                }
                // The history is persistence's alone. What a step *did* arrives
                // as the ordinary events for whatever it changed, so a browser
                // has already been told everything it can act on.
                ClientEvent::HistoryChanged => {}
                ClientEvent::SnippetRemoved(track_id, snippet_id) => {
                    server.broadcast(api::StateEvent::SnippetRemoved(
                        api::SnippetRemovedEvent {
                            snippet_id,
                            track_id,
                        },
                    ))?;
                }
                ClientEvent::RecordingUpdated(recording_id) => {
                    let Some(recording) = shared.recording(recording_id) else {
                        continue;
                    };

                    server.broadcast(recording_event(&recording))?;
                }
                ClientEvent::RecordingRemoved(recording_id) => {
                    server.broadcast(api::StateEvent::RecordingRemoved(
                        api::RecordingRemovedEvent { recording_id },
                    ))?;
                }
                ClientEvent::TransportChanged => {
                    server.broadcast(transport_event(&shared))?;
                }
                ClientEvent::GraphLinkUpdated(_, id) => {
                    let graph_links = shared.graph_links().lock();

                    let Some(gl) = graph_links.get(&id) else {
                        continue;
                    };

                    server.broadcast(api::StateEvent::GraphLinkUpdated(
                        api::GraphLinkUpdatedEvent {
                            id,
                            port: gl.port,
                            channel: gl.channel,
                            direction: gl.direction,
                            rule: gl.rule.clone(),
                            enabled: gl.enabled,
                        },
                    ))?;
                }
                ClientEvent::GraphLinkRemoved(_, id) => {
                    server.broadcast(api::StateEvent::GraphLinkRemoved(
                        api::GraphLinkRemovedEvent { id },
                    ))?;
                }
                // Nothing about the rule moved, so there is nothing to tell a
                // browser: what comes of it arrives as the runtime links the
                // reconciler publishes, which is what the patchbay already draws
                // and the only thing that actually changes.
                ClientEvent::GraphLinkReapplied(_) => {}
                // The graph is sent on exactly as it was observed: there is no
                // authoritative copy of it here to look anything up in, and
                // nothing this layer knows that the browser does not.
                ClientEvent::GraphNodeUpdated(node) => {
                    server.broadcast(api::StateEvent::GraphNodeUpdated(node))?;
                }
                ClientEvent::GraphNodeRemoved(id) => {
                    server.broadcast(api::StateEvent::GraphNodeRemoved(
                        api::GraphObjectRemovedEvent { id },
                    ))?;
                }
                ClientEvent::GraphPortUpdated(port) => {
                    server.broadcast(api::StateEvent::GraphPortUpdated(port))?;
                }
                ClientEvent::GraphPortRemoved(id) => {
                    server.broadcast(api::StateEvent::GraphPortRemoved(
                        api::GraphObjectRemovedEvent { id },
                    ))?;
                }
                ClientEvent::ForeignLinksChanged => {
                    let links = shared.foreign_links().lock().clone();

                    server.broadcast(api::StateEvent::ForeignLinksUpdated(
                        api::ForeignLinksEvent { links },
                    ))?;
                }
                ClientEvent::SharedDevicesChanged => {
                    let devices = shared.shared_devices().lock().clone();

                    server.broadcast(api::StateEvent::SharedDevicesUpdated(
                        api::SharedDevicesEvent { devices },
                    ))?;
                }
                ClientEvent::PluginsChanged(host) => {
                    let plugins = shared.plugins().lock();

                    if let Some(chain) = plugins.get(&host) {
                        for p in chain {
                            server.broadcast(plugin_event(host, p))?;
                        }
                    }
                }
                // Both name exactly one plugin, so both restate exactly one.
                ClientEvent::PluginAdded(host, plugin_id)
                | ClientEvent::PluginSettingChanged {
                    host, plugin_id, ..
                } => {
                    let plugins = shared.plugins().lock();

                    if let Some(plugin) = plugins
                        .get(&host)
                        .and_then(|chain| chain.iter().find(|p| p.id == plugin_id))
                    {
                        server.broadcast(plugin_event(host, plugin))?;
                    }
                }
                ClientEvent::PluginRemoved(host, id) => {
                    server.broadcast(api::StateEvent::PluginRemoved(api::PluginRemovedEvent {
                        host,
                        id,
                    }))?;
                }
                ClientEvent::AnalyzerSettingChanged { .. }
                | ClientEvent::AnalyzerViewRemoved { .. }
                | ClientEvent::PluginOutViewChanged { .. }
                | ClientEvent::PluginOutViewRemoved { .. }
                | ClientEvent::ForceQuantum { .. } => {
                    // Originated here and addressed to the audio backend, which
                    // is the only client holding a PipeWire connection to act on
                    // it. What came of it arrives as a graph clock update.
                }
            }
        }

        // Control state arrives via a coalescing dirty flag rather than per-change
        // events, so a knob drag queues no work; the state is small enough that a
        // full re-sync per burst is cheap. Attributed, and this is where it matters
        // most: a drag is coalesced because it outruns reporting, so a re-sync would
        // restate a gain the hand has moved past. Whoever asked drops it.
        if let Some(origin) = client.take_state_dirty() {
            let server = &mut Reporting {
                server: &mut *server,
                origin,
            };

            let ports = shared.ports().lock();

            // Configuration goes out with it: this is also the re-sync a client
            // gets on connect, so it has to restate a port whole.
            for p in ports.values() {
                server.broadcast(port_event(p.id, p))?;

                for field in api::ConfigField::PORT {
                    if let Some(value) = p.config(field) {
                        server.broadcast(port_config_event(p.id, field, value))?;
                    }
                }
            }

            // A pass of its own, after every port has been stated: a direct out
            // joins two of them, and a client that has not been told about the
            // destination has nothing to draw the route against.
            for p in ports.values() {
                for (&to, &output) in p.outputs.iter() {
                    server.broadcast(port_output_event(p.id, to, output))?;
                }
            }

            drop(ports);

            let buses = shared.shared_buses();

            for b in buses.values() {
                server.broadcast(bus_event(b.id, b))?;

                for field in api::ConfigField::BUS {
                    if let Some(value) = b.config(field) {
                        server.broadcast(bus_config_event(b.id, field, value))?;
                    }
                }

                for (&port, bi) in b.inputs.iter() {
                    server.broadcast(bus_input_event(b.id, port, bi))?;
                }

                for (&port, bo) in b.outputs.iter() {
                    server.broadcast(bus_output_event(b.id, port, bo))?;
                }
            }

            drop(buses);

            // A DCA is nothing but a fader, so a knob-rate change to one is
            // exactly what this flag exists to batch. Its assignments are not
            // restated: they are not knob-rate, and a client that made one has
            // already applied it.
            let dcas = shared.dcas().lock();

            for d in dcas.values() {
                server.broadcast(dca_event(d.id, d))?;

                for field in api::ConfigField::DCA {
                    if let Some(value) = d.config(field) {
                        server.broadcast(dca_config_event(d.id, field, value))?;
                    }
                }
            }

            drop(dcas);

            let plugins = shared.plugins().lock();

            for (&host, chain) in plugins.iter() {
                for p in chain {
                    server.broadcast(plugin_event(host, p))?;
                }
            }

            drop(plugins);

            // A track's playback fader and mute are knob-rate, so they arrive
            // here rather than as an event each. Its takes are not restated:
            // they are not knob-rate, and this pass runs on every burst — one
            // fader move would otherwise re-state every take in the mixer.
            let tracks = shared.tracks().lock();

            for t in tracks.values() {
                server.broadcast(track_event(t.id, t))?;

                for field in api::ConfigField::TRACK {
                    if let Some(value) = t.config(field) {
                        server.broadcast(track_config_event(t.id, field, value))?;
                    }
                }
            }
        }

        Ok(())
    }

    /// The wire form of a port's columns. Its configuration travels separately,
    /// one event per key.
    fn port_event(port_id: api::PortId, p: &shared::Port) -> api::StateEvent {
        api::StateEvent::PortUpdated(api::PortUpdatedEvent {
            direction: p.direction,
            port_id,
            order: p.order,
            kind: p.kind,
            signal: p.signal,
            gain: p.state.gain,
            trim: p.trim,
            polarity: p.polarity,
            balance: p.balance,
            mute: p.state.mute,
            solo: p.state.solo,
            solo_safe: p.state.solo_safe,
            analyze: p.analyze,
            meter: p.meter_insertion,
            monitor: p.monitor,
            record: p.record,
        })
    }

    /// The wire form of a DCA's columns. Its configuration travels separately,
    /// one event per key, exactly as a port's or a bus's does.
    fn dca_event(dca_id: api::DcaId, d: &shared::Dca) -> api::StateEvent {
        api::StateEvent::DcaUpdated(api::DcaUpdatedEvent {
            dca_id,
            order: d.order,
            gain: d.state.gain,
            mute: d.state.mute,
            solo: d.state.solo,
            solo_safe: d.state.solo_safe,
        })
    }

    fn dca_config_event(
        dca_id: api::DcaId,
        field: api::ConfigField,
        value: api::Value,
    ) -> api::StateEvent {
        api::StateEvent::DcaConfigUpdated(api::DcaConfigUpdatedEvent {
            dca_id,
            key: field.key(),
            value,
        })
    }

    fn port_config_event(
        port_id: api::PortId,
        field: api::ConfigField,
        value: api::Value,
    ) -> api::StateEvent {
        api::StateEvent::PortConfigUpdated(api::PortConfigUpdatedEvent {
            port_id,
            key: field.key(),
            value,
        })
    }

    /// One application-level setting, whichever set it belongs to.
    fn config_event(
        key: api::ConfigKey,
        value: api::Value,
        scope: api::ConfigScope,
    ) -> api::StateEvent {
        api::StateEvent::ConfigUpdated(api::ConfigUpdatedEvent { key, value, scope })
    }

    fn session_config_event(
        session_id: api::SessionId,
        field: api::ConfigField,
        value: api::Value,
    ) -> api::StateEvent {
        api::StateEvent::SessionConfigUpdated(api::SessionConfigUpdatedEvent {
            session_id,
            key: field.key(),
            value,
        })
    }

    /// Move this socket into a session and state everything it is showing.
    fn join_session(
        server: &mut ws::Server<axum08::AxumServer, MyHandler>,
        client: &SharedClient,
        session_id: api::SessionId,
    ) -> Result<()> {
        let shared = client.shared();

        let session_id = if shared.sessions().lock().contains_key(&session_id) {
            session_id
        } else {
            api::SessionId::DEFAULT
        };

        client.join_session(session_id);

        // Announced before its settings, so a client discards what it was
        // showing and then hears what it is showing now.
        server.broadcast(api::StateEvent::SessionJoined(api::SessionJoinedEvent {
            session_id,
        }))?;

        {
            let config = shared.session_config().lock();

            if let Some(settings) = config.get(&session_id) {
                for (key, payload) in settings {
                    server.broadcast(config_event(
                        *key,
                        payload.clone(),
                        api::ConfigScope::Session,
                    ))?;
                }
            }
        }

        // What closes the join. Everything above is one row per window and one
        // per setting, and a client redrawing on each of them draws the
        // arrangement being assembled a window at a time, which is exactly what
        // the controller coming up looked like. Between the join and this the
        // client applies without waking anything.
        server.broadcast(api::StateEvent::SessionStated)?;

        Ok(())
    }

    fn bus_config_event(
        bus_id: api::BusId,
        field: api::ConfigField,
        value: api::Value,
    ) -> api::StateEvent {
        api::StateEvent::BusConfigUpdated(api::BusConfigUpdatedEvent {
            bus_id,
            key: field.key(),
            value,
        })
    }

    /// The wire form of a bus, which both the event path and the bulk re-sync
    /// broadcast identically.
    fn bus_event(bus_id: api::BusId, bus: &shared::Bus) -> api::StateEvent {
        api::StateEvent::BusUpdated(api::BusUpdatedEvent {
            bus_id,
            order: bus.order,
            kind: bus.kind,
            signal: bus.signal,
            gain: bus.state.gain,
            balance: bus.balance,
            mute: bus.state.mute,
            solo: bus.state.solo,
            solo_safe: bus.state.solo_safe,
            meter: bus.meter_insertion,
            analyze: bus.analyze,
            record: bus.record,
        })
    }

    /// The wire form of a recording track's columns. Its configuration travels
    /// separately, one event per key, exactly as a bus's does.
    fn track_event(track_id: api::TrackId, t: &shared::Track) -> api::StateEvent {
        api::StateEvent::TrackUpdated(api::TrackUpdatedEvent {
            track_id,
            order: t.order,
            target: t.target,
            insertion: t.insertion,
            channels: t.channels,
            feed: t.feed,
            fold: t.fold,
            armed: t.state.armed,
            gain: t.state.gain,
            muted: t.state.muted,
            soloed: t.state.soloed,
        })
    }

    /// The wire form of one of a track's configuration values.
    fn track_config_event(
        track_id: api::TrackId,
        field: api::ConfigField,
        value: api::Value,
    ) -> api::StateEvent {
        api::StateEvent::TrackConfigUpdated(api::TrackConfigUpdatedEvent {
            track_id,
            key: field.key(),
            value,
        })
    }

    /// What the playhead is doing, and where takes are written.
    fn transport_event(shared: &shared::SharedState<'_>) -> api::StateEvent {
        api::StateEvent::TransportUpdated(api::TransportEvent {
            transport: shared.transport().load(),
            directory: shared.tracks_directory().display().to_string(),
        })
    }

    /// The wire form of one recording.
    fn recording_event(r: &shared::Recording) -> api::StateEvent {
        api::StateEvent::RecordingUpdated(api::RecordingUpdatedEvent {
            recording_id: r.id,
            file: r.file.clone(),
            rate: r.rate,
            channels: r.channels,
            format: r.format,
            frames: r.frames,
        })
    }

    /// The wire form of one take.
    fn snippet_event(track_id: api::TrackId, s: &shared::Snippet) -> api::StateEvent {
        api::StateEvent::SnippetUpdated(api::SnippetUpdatedEvent {
            snippet_id: s.id,
            track_id,
            at: s.at,
            ord: s.ord,
            recording: s.recording,
            muted: s.muted,
            parts: s
                .parts
                .iter()
                .map(|part| api::SnippetPart {
                    recording_id: part.recording_id,
                    start: part.start,
                    offset: part.offset,
                    len: part.len,
                    fade_in: part.fade_in,
                    fade_out: part.fade_out,
                    shape: part.shape,
                    fade_shape: part.fade_shape,
                })
                .collect(),
        })
    }

    /// The wire form of one source feeding a bus.
    fn bus_input_event(
        bus_id: api::BusId,
        from_port: api::PortId,
        bi: &shared::BusInput,
    ) -> api::StateEvent {
        api::StateEvent::BusInputUpdated(api::BusInputUpdatedEvent {
            bus_id,
            from_port,
            enabled: bi.enabled,
            gain: bi.state.gain,
            balance: bi.balance,
            mute: bi.state.mute,
            solo: bi.state.solo,
            solo_safe: bi.state.solo_safe,
            analyze: bi.analyze,
            meter: bi.meter_insertion,
            insertion: bi.insertion,
            channels: bi.channels,
        })
    }

    /// The wire form of one destination the bus mix is delivered to.
    fn bus_output_event(
        bus_id: api::BusId,
        to_port: api::PortId,
        bo: &shared::BusOutput,
    ) -> api::StateEvent {
        api::StateEvent::BusOutputUpdated(api::BusOutputUpdatedEvent {
            bus_id,
            to_port,
            channels: bo.channels,
        })
    }

    /// The wire form of one direct out: an input delivered straight to an
    /// output, with no bus in between.
    fn port_output_event(
        from_port: api::PortId,
        to_port: api::PortId,
        output: crate::shared::PortOutput,
    ) -> api::StateEvent {
        api::StateEvent::PortOutputUpdated(api::PortOutputUpdatedEvent {
            from_port,
            to_port,
            channels: output.channels,
            insertion: output.insertion,
        })
    }

    /// What the graph clock is doing, gathered from the cells the audio backend
    /// publishes into.
    fn graph_clock_event(client: &SharedClient) -> api::GraphClockEvent {
        let shared = client.shared();
        let clock = shared.graph_clock();
        let settings = clock.settings;

        api::GraphClockEvent {
            quantum: Some(shared.graph_quantum()).filter(|&q| q != 0),
            rate: Some(shared.graph_rate()).filter(|&r| r != 0),
            format: clock.format.map(str::to_owned),
            default_quantum: settings.quantum,
            default_rate: settings.rate,
            forced_quantum: settings.forced_quantum(),
            forced_rate: settings.forced_rate(),
            min_quantum: settings.min_quantum,
            max_quantum: settings.max_quantum,
            quantum_limit: settings.quantum_limit,
            writable: clock.writable,
            realtime_supported: realtime::SUPPORTED,
            realtime_wanted: clock.realtime_wanted,
            realtime: clock.realtime,
            backends: crate::audio_backend_statuses(),
            backend_wanted: clock.backend_wanted,
            backend: clock.backend,
        }
    }

    /// Whether livemix starts with the session, asked of the platform.
    async fn autostart_event(autostart: Option<&Arc<autostart::Autostart>>) -> api::AutostartEvent {
        let Some(autostart) = autostart else {
            return api::AutostartEvent::default();
        };

        match autostart.status().await {
            Ok(status) => api::AutostartEvent {
                supported: status.supported,
                enabled: status.enabled,
            },
            Err(error) => {
                tracing::warn!("Failed to read autostart status: {error}");
                api::AutostartEvent::default()
            }
        }
    }

    /// Where this server is listening, and where else it could be.
    fn server_event(bound: &Bound, taking: &crate::network::Offer) -> api::ServerEvent {
        let mut addresses = system::interfaces()
            .into_iter()
            .map(|interface| api::ServerAddress {
                loopback: interface.address.is_loopback(),
                name: interface.name,
                address: interface.address.to_string(),
            })
            .collect::<Vec<_>>();

        // Ordered here so that the comparison below is about the addresses
        // rather than about the order the kernel happened to list them in, and
        // so that a settings page does not reshuffle its own list under the
        // pointer.
        addresses.sort_by(|a, b| (&a.name, &a.address).cmp(&(&b.name, &b.address)));

        api::ServerEvent {
            bound: bound.bound.borrow().address.clone(),
            binding: bound.bound.borrow().bind.clone(),
            launched: bound.launched.clone(),
            satellite: bound.satellite,
            addresses,
            // Only once there is something there. The directory is made when
            // logging starts, so one that does not exist is a run that could not
            // open a log at all — and a page offering to show an empty path is
            // worse than one that says nothing.
            logs: crate::logging::directory()
                .filter(|dir| dir.is_dir())
                .map(|dir| dir.display().to_string()),
            // Read on this tick rather than pushed, which is what makes it free:
            // the loop below already recomputes this event and only broadcasts
            // when it differs, so a port that moved says so on the next tick and
            // one that has not costs nothing.
            datagrams: *taking.borrow(),
        }
    }

    /// The wire form of a plugin instance, settings and all.
    fn plugin_event(host: api::ChainHost, p: &shared::Plugin) -> api::StateEvent {
        api::StateEvent::PluginUpdated(api::PluginUpdatedEvent {
            host,
            id: p.id,
            kind: p.kind,
            insertion: p.insertion,
            order: p.order,
            enabled: p.enabled,
            settings: p
                .settings()
                .map(|(key, value)| (key.to_string(), value.clone()))
                .collect(),
            sidechain: p.sidechain,
            output: p.output,
            in_chain: p.in_chain,
            taps: p.taps.clone(),
        })
    }

    async fn run(
        socket: WebSocket,
        client: SharedClient,
        autostart: Option<Arc<autostart::Autostart>>,
        bound: Arc<Bound>,
        // Which port datagrams are actually being taken on, for the half of
        // `server_event` that moves while livemix runs.
        taking: crate::network::Offer,
        stopping: crate::application::Stopping,
        peaks: Arc<crate::tracks::peaks::Cache>,
        channels: ws::Channels,
    ) -> Result<()> {
        // Channels are allocated across every socket rather than per socket, so an
        // identifier names one browser for the whole server. Nothing is written
        // until the format is negotiated: `connect` sends the hello and flushes the
        // reply before handing back a `Server`, so no body can be broadcast that
        // the client cannot decode — which a dynamic `musli::value::Value` needs.
        // Kept as well as handed on: the handler uses it to *ask* for a
        // restart, and the loop below waits on it to hear that one has been
        // asked for by anybody.
        let ending = stopping.clone();

        let mut server = axum08::server(
            socket,
            MyHandler {
                client: client.clone(),
                autostart: autostart.clone(),
                stopping,
                peaks,
            },
        )
        .with_channel_allocator(channels)
        .connect()
        .await?;

        client.initialize();
        server.broadcast(api::StateEvent::Connected)?;
        server_updates(&mut server, &client)?;

        // Stated up front rather than waited for: what the graph is running is
        // part of the picture a client needs before it draws anything, and the
        // clock changes far too rarely to be worth a place in the event flow.
        let mut last_clock = graph_clock_event(&client);
        server.broadcast(api::StateEvent::GraphClockUpdated(last_clock.clone()))?;

        // And what each open device is doing, so a page opened after the fault
        // still shows it. These are totals since a device was opened rather than
        // a rolling window, so a client that connects late has missed nothing.
        let mut last_devices = api::DevicesHealthEvent {
            devices: client.shared().device_health(),
        };

        server.broadcast(api::StateEvent::DevicesHealthUpdated(last_devices.clone()))?;

        // Likewise, and for the same reason it is polled below rather than
        // pushed: nothing inside livemix knows when it changes.
        let mut last_autostart = autostart_event(autostart.as_ref()).await;
        server.broadcast(api::StateEvent::AutostartUpdated(last_autostart))?;

        // Where this server is, which never changes while it runs, beside the
        // addresses it could be moved to, which do. Sent as one message because
        // the page that draws them is one page, and neither half means much
        // without the other: a list of addresses is only a set of choices once
        // you can see which of them is in force.
        let mut last_server = server_event(&bound, &taking);
        server.broadcast(api::StateEvent::ServerUpdated(last_server.clone()))?;

        // The whole history, once. Every client gets the same hour, including
        // the part restored from the last run, so a browser opened just now and
        // one that has been up all day draw the same chart. After this only the
        // windows pushed since go out, because restating an hour once a second
        // to say that one second has passed is the same hundred kilobytes over
        // and over.
        //
        // Where the history ends is read with it, under the one lock, so a
        // window pushed between handing it over and noting where it stopped is
        // neither sent twice nor missed.
        let (first, history) = client.shared().timings_history();
        let mut timings_seq = first + history.len() as u64;

        server.broadcast(api::StateEvent::TimingsHistory(api::TimingsHistoryEvent {
            first,
            samples: history,
        }))?;

        server.broadcast(api::StateEvent::Started)?;

        let mut samples = Vec::new();
        let mut plugin_levels = Vec::new();
        let mut spectra = SpectraFrame::default();
        let mut timings = time::interval(Duration::from_secs(1));

        loop {
            tokio::select! {
                () = client.notified() => {
                    server_updates(&mut server, &client)?;
                }
                _ = timings.tick() => {
                    let t = client.shared().get_timings();

                    server.broadcast(api::StateEvent::TimingsUpdated(api::TimingsEvent {
                        sum: t.sum,
                        sum_squares: t.sum_squares,
                        count: t.count,
                        min: t.min,
                        max: t.max,
                        health: t.health,
                    }))?;

                    // What the history has actually grown by, asked for by
                    // sequence rather than taken from the reading above. This
                    // tick and the audio thread's are two one-second clocks that
                    // drift against each other, so a client appending whatever
                    // the live reading happened to be stored some windows twice
                    // and missed others: harmless while a window was only cycle
                    // times, and a lie now that each one carries the glitches
                    // counted under it. Usually one window, and nothing is sent
                    // when there is nothing new.
                    let (first, windows) = client.shared().timings_since(timings_seq);
                    timings_seq = first + windows.len() as u64;

                    if !windows.is_empty() {
                        server.broadcast(api::StateEvent::TimingsWindows(
                            api::TimingsWindowsEvent { first, samples: windows },
                        ))?;
                    }

                    // What each device is doing, on the same terms as the clock
                    // below: polled here, and sent only when it differs from
                    // what this socket last said. Every counter in it either
                    // stands still or settles — the faults do not move on a desk
                    // that is not glitching, and the slack is a minimum since
                    // the device opened, so it ratchets down over the first
                    // seconds and then holds. A desk running cleanly stops
                    // sending this rather than restating it every second.
                    let devices = api::DevicesHealthEvent {
                        devices: client.shared().device_health(),
                    };

                    if devices != last_devices {
                        last_devices = devices.clone();
                        server.broadcast(api::StateEvent::DevicesHealthUpdated(devices))?;
                    }

                    // Polled on the same tick rather than pushed from the audio
                    // thread: a quantum change is rare, and a client that hears
                    // about it a moment late has lost nothing. Only differences
                    // go out, so a settled graph costs one comparison a second.
                    let clock = graph_clock_event(&client);

                    if clock != last_clock {
                        last_clock = clock.clone();
                        server.broadcast(api::StateEvent::GraphClockUpdated(clock))?;
                    }

                    // Polled for two reasons at once: it is how a change made on
                    // *another* socket reaches this one, since each socket
                    // broadcasts only to itself, and it is the only way a change
                    // made in the desktop's own startup settings is ever noticed.
                    // One small read out of the config directory a second.
                    let event = autostart_event(autostart.as_ref()).await;

                    if event != last_autostart {
                        last_autostart = event;
                        server.broadcast(api::StateEvent::AutostartUpdated(event))?;
                    }

                    // On the same tick and for the first of those two reasons:
                    // nothing inside livemix is told when an interface comes up,
                    // so a settings page offering somewhere to listen would
                    // otherwise be offering the addresses this machine had when
                    // the page was opened.
                    let event = server_event(&bound, &taking);

                    if event != last_server {
                        last_server = event.clone();
                        server.broadcast(api::StateEvent::ServerUpdated(event))?;
                    }
                }
                _ = client.samples_notified() => {
                    samples.clear();

                    client.take_samples(&mut samples);

                    // Plugin levels are read straight from their cells rather
                    // than routed through the sampler: they are already atomic,
                    // and reading them here pairs them with the meters of the
                    // same instant.
                    plugin_levels.clear();

                    for chain in client.shared().plugins().lock().values() {
                        for p in chain.iter().filter(|p| p.enabled) {
                            plugin_levels.push((p.id, p.levels.load()));
                        }
                    }

                    // The playhead rides here for the reason the plugin levels
                    // do: it is read at frame rate and drawn against, not state
                    // to be agreed on. A position broadcast as state would be
                    // sixty state events a second, each of which every browser
                    // would have to decide whether to drop as its own.
                    server.broadcast(api::SamplesBody {
                        samples: samples.clone(),
                        plugins: plugin_levels.clone(),
                        transport: client.shared().transport().load(),
                    })?;
                }
                _ = client.spectra_notified() => {
                    // Swap the latest frame out of the client's exchange and,
                    // only if one was pending, encode it for the socket. The
                    // owned `Vec` here is the single unavoidable copy at the
                    // wire boundary; everything upstream of it is allocation
                    // free.
                    if client.take_spectra(&mut spectra) {
                        let sample_rate = client.shared().graph_rate();
                        let band_count = spectra
                            .iter()
                            .map(|(_, _, _, bands, _)| bands)
                            .filter(|&bands| {
                                (api::MIN_SPECTRUM_BANDS..=api::MAX_SPECTRUM_BANDS)
                                    .contains(&bands)
                            })
                            .max()
                            .unwrap_or(api::DEFAULT_SPECTRUM_BANDS);

                        server.broadcast(api::SpectraBody {
                            sample_rate,
                            bands: (0..band_count)
                                .map(|index| api::spectrum_band(index, band_count, sample_rate))
                                .collect(),
                            spectra: spectra
                                .iter()
                                // A resolution change reaches each target on its
                                // next audio block. Avoid pairing an older frame
                                // with the new shared band layout meanwhile.
                                .filter(|(_, _, _, bands, _)| *bands == band_count)
                                .map(|(target, insertion, channels, _, magnitudes)| api::Spectrum {
                                    target,
                                    insertion,
                                    channels: channels as u32,
                                    magnitudes: magnitudes.to_vec(),
                                })
                                .collect(),
                        })?;
                    }
                }
                result = server.run() => {
                    result?;
                    break;
                }
                // **A socket ends when the desk does.** Nothing else in here
                // says so: a connection is driven by its own traffic, so one
                // that nobody is typing at outlives the run that served it and
                // is left to die with the process. That is a restart waiting on
                // a page nobody is looking at, and under a test it is a run that
                // never returns; see `TODO.md` on the `crates/cli` hang.
                _ = ending.asked() => {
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
            tracing::trace!("Connection open");

            if let Err(error) = run(
                socket, client, autostart, bound, taking, stopping, peaks, channels,
            )
            .await
            {
                tracing::error!("Failed to broadcast volume update: {error}");

                let mut source = error.source();

                while let Some(e) = source.take() {
                    tracing::error!("Caused by: {e}");
                    source = e.source();
                }
            };

            tracing::trace!("Connection closed");
        };

        future.instrument(span)
    })
}

#[derive(Clone)]
struct MyHandler {
    client: SharedClient,
    autostart: Option<Arc<autostart::Autostart>>,
    stopping: crate::application::Stopping,
    peaks: Arc<crate::tracks::peaks::Cache>,
}

impl ws::Handler for MyHandler {
    type Id = api::Request;
    type Response = Result<()>;

    async fn handle(
        &self,
        id: Self::Id,
        incoming: &mut ws::Incoming<'_>,
        outgoing: &mut ws::Outgoing<'_>,
    ) -> Self::Response {
        // Every change below was asked for by whoever is on the other end of
        // this socket, so all of it is reported with their channel attached.
        // Reached for once here rather than per arm: an arm that reached for the
        // state plainly would be reporting a client's own edit back to it as if
        // livemix had decided it, which is the thing that fights their controller.
        let shared = self.client.shared_from(incoming.channel());

        match id {
            api::Request::AddPort => {
                let Some(request) = incoming.read::<api::AddPortRequest>() else {
                    return Ok(());
                };

                shared.add_port(request.direction, request.kind, request.signal);
                outgoing.write(api::Empty);
            }
            api::Request::SetPortConfig => {
                let Some(request) = incoming.read::<api::SetPortConfigRequest>() else {
                    return Ok(());
                };

                shared.set_port_config(request.port_id, request.key, request.value);
                outgoing.write(api::Empty);
            }
            api::Request::SetPortKind => {
                let Some(request) = incoming.read::<api::SetPortKindRequest>() else {
                    return Ok(());
                };

                shared.set_port_kind(request.port_id, request.kind);
                outgoing.write(api::Empty);
            }
            api::Request::RemovePort => {
                let Some(request) = incoming.read::<api::RemovePortRequest>() else {
                    return Ok(());
                };

                shared.remove_port(request.port_id);
                outgoing.write(api::Empty);
            }
            api::Request::ReorderPort => {
                let Some(request) = incoming.read::<api::ReorderPortRequest>() else {
                    return Ok(());
                };

                shared.reorder_port(request.port_id, request.delta);
                outgoing.write(api::Empty);
            }
            api::Request::AddBus => {
                let Some(request) = incoming.read::<api::AddBusRequest>() else {
                    return Ok(());
                };

                shared.add_bus(request.kind, request.signal);
                outgoing.write(api::Empty);
            }
            api::Request::SetBusConfig => {
                let Some(request) = incoming.read::<api::SetBusConfigRequest>() else {
                    return Ok(());
                };

                shared.set_bus_config(request.bus_id, request.key, request.value);
                outgoing.write(api::Empty);
            }
            api::Request::SetBusKind => {
                let Some(request) = incoming.read::<api::SetBusKindRequest>() else {
                    return Ok(());
                };

                shared.set_bus_kind(request.bus_id, request.kind);
                outgoing.write(api::Empty);
            }
            api::Request::RemoveBus => {
                let Some(request) = incoming.read::<api::RemoveBusRequest>() else {
                    return Ok(());
                };

                shared.remove_bus(request.bus_id);
                outgoing.write(api::Empty);
            }
            api::Request::ReorderBus => {
                let Some(request) = incoming.read::<api::ReorderBusRequest>() else {
                    return Ok(());
                };

                shared.reorder_bus(request.bus_id, request.delta);
                outgoing.write(api::Empty);
            }
            api::Request::AddDca => {
                // Read for its side effect of validating the body: a DCA has
                // nothing to say about itself on the way in, so there is no
                // field to bind.
                if incoming.read::<api::AddDcaRequest>().is_none() {
                    return Ok(());
                }

                shared.add_dca();
                outgoing.write(api::Empty);
            }
            api::Request::SetDcaConfig => {
                let Some(request) = incoming.read::<api::SetDcaConfigRequest>() else {
                    return Ok(());
                };

                shared.set_dca_config(request.dca_id, request.key, request.value);
                outgoing.write(api::Empty);
            }
            api::Request::RemoveDca => {
                let Some(request) = incoming.read::<api::RemoveDcaRequest>() else {
                    return Ok(());
                };

                shared.remove_dca(request.dca_id);
                outgoing.write(api::Empty);
            }
            api::Request::ReorderDca => {
                let Some(request) = incoming.read::<api::ReorderDcaRequest>() else {
                    return Ok(());
                };

                shared.reorder_dca(request.dca_id, request.delta);
                outgoing.write(api::Empty);
            }
            api::Request::AssignDca => {
                let Some(request) = incoming.read::<api::AssignDcaRequest>() else {
                    return Ok(());
                };

                shared.assign_dca(request.dca_id, request.target, request.assigned);
                outgoing.write(api::Empty);
            }
            api::Request::SetPortMonitor => {
                let Some(request) = incoming.read::<api::SetPortMonitorRequest>() else {
                    return Ok(());
                };

                shared.set_port_monitor(request.port_id, request.monitor);
                outgoing.write(api::Empty);
            }
            api::Request::SetSoloSafe => {
                let Some(request) = incoming.read::<api::SetSoloSafeRequest>() else {
                    return Ok(());
                };

                shared.set_solo_safe(request.target, request.solo_safe);
                outgoing.write(api::Empty);
            }
            api::Request::UpdateState => {
                let Some(request) = incoming.read::<api::UpdateStateRequest>() else {
                    return Ok(());
                };

                shared.update_state(request.target, move |state| {
                    state.gain = request.gain;
                    state.mute = request.mute;
                    state.solo = request.solo;
                });

                outgoing.write(api::Empty);
            }
            api::Request::SetPortAnalyze => {
                let Some(request) = incoming.read::<api::SetPortAnalyzeRequest>() else {
                    return Ok(());
                };

                shared.set_port_analyze(request.port_id, request.analyze);

                outgoing.write(api::Empty);
            }
            api::Request::SetBusAnalyze => {
                let Some(request) = incoming.read::<api::SetBusAnalyzeRequest>() else {
                    return Ok(());
                };

                shared.set_bus_analyze(request.bus_id, request.analyze);

                outgoing.write(api::Empty);
            }
            api::Request::SetPortMeter => {
                let Some(request) = incoming.read::<api::SetPortMeterRequest>() else {
                    return Ok(());
                };

                shared.set_port_meter_insertion(request.port_id, request.meter);

                outgoing.write(api::Empty);
            }
            api::Request::SetPortTrim => {
                let Some(request) = incoming.read::<api::SetPortTrimRequest>() else {
                    return Ok(());
                };

                shared.set_port_trim(request.port_id, request.trim);

                outgoing.write(api::Empty);
            }
            api::Request::SetPortPolarity => {
                let Some(request) = incoming.read::<api::SetPortPolarityRequest>() else {
                    return Ok(());
                };

                shared.set_port_polarity(request.port_id, request.polarity);

                outgoing.write(api::Empty);
            }
            api::Request::SetPortBalance => {
                let Some(request) = incoming.read::<api::SetPortBalanceRequest>() else {
                    return Ok(());
                };

                shared.set_port_balance(request.port_id, request.balance);

                outgoing.write(api::Empty);
            }
            api::Request::SetBusInputAnalyze => {
                let Some(request) = incoming.read::<api::SetBusInputAnalyzeRequest>() else {
                    return Ok(());
                };

                shared.set_bus_input_analyze(request.bus_id, request.from_port, request.analyze);

                outgoing.write(api::Empty);
            }
            api::Request::SetBusBalance => {
                let Some(request) = incoming.read::<api::SetBusBalanceRequest>() else {
                    return Ok(());
                };

                shared.set_bus_balance(request.bus_id, request.balance);

                outgoing.write(api::Empty);
            }
            api::Request::SetBusInputBalance => {
                let Some(request) = incoming.read::<api::SetBusInputBalanceRequest>() else {
                    return Ok(());
                };

                shared.set_bus_input_balance(request.bus_id, request.from_port, request.balance);

                outgoing.write(api::Empty);
            }
            api::Request::SetBusInputMeter => {
                let Some(request) = incoming.read::<api::SetBusInputMeterRequest>() else {
                    return Ok(());
                };

                // A route has no chain of its own for a tap to sit after, so its
                // meter only has the two fader-relative points; anything else is
                // narrowed to the side of the fader it named.
                shared.set_bus_input_meter_insertion(
                    request.bus_id,
                    request.from_port,
                    request.meter.to_chain(),
                );

                outgoing.write(api::Empty);
            }
            api::Request::SetBusInputInsertion => {
                let Some(request) = incoming.read::<api::SetBusInputInsertionRequest>() else {
                    return Ok(());
                };

                shared.set_bus_input_insertion(
                    request.bus_id,
                    request.from_port,
                    request.insertion,
                );

                outgoing.write(api::Empty);
            }
            api::Request::SetBusInputChannels => {
                let Some(request) = incoming.read::<api::SetBusInputChannelsRequest>() else {
                    return Ok(());
                };

                shared.set_bus_input_channels(request.bus_id, request.from_port, request.channels);

                outgoing.write(api::Empty);
            }
            api::Request::SetBusOutputChannels => {
                let Some(request) = incoming.read::<api::SetBusOutputChannelsRequest>() else {
                    return Ok(());
                };

                shared.set_bus_output_channels(request.bus_id, request.to_port, request.channels);

                outgoing.write(api::Empty);
            }
            api::Request::SetPortOutputChannels => {
                let Some(request) = incoming.read::<api::SetPortOutputChannelsRequest>() else {
                    return Ok(());
                };

                shared.set_port_output_channels(
                    request.from_port,
                    request.to_port,
                    request.channels,
                );

                outgoing.write(api::Empty);
            }
            api::Request::SetPortOutputInsertion => {
                let Some(request) = incoming.read::<api::SetPortOutputInsertionRequest>() else {
                    return Ok(());
                };

                shared.set_port_output_insertion(
                    request.from_port,
                    request.to_port,
                    request.insertion,
                );

                outgoing.write(api::Empty);
            }
            api::Request::SetBusMeter => {
                let Some(request) = incoming.read::<api::SetBusMeterRequest>() else {
                    return Ok(());
                };

                shared.set_bus_meter_insertion(request.bus_id, request.meter);

                outgoing.write(api::Empty);
            }
            api::Request::AddPlugin => {
                let Some(request) = incoming.read::<api::AddPluginRequest>() else {
                    return Ok(());
                };

                shared.add_plugin(
                    request.host,
                    request.kind,
                    request.insertion.to_chain(),
                    request.position,
                );

                outgoing.write(api::Empty);
            }
            api::Request::RemovePlugin => {
                let Some(request) = incoming.read::<api::RemovePluginRequest>() else {
                    return Ok(());
                };

                shared.remove_plugin(request.host, request.plugin_id);

                outgoing.write(api::Empty);
            }
            api::Request::PlacePlugin => {
                let Some(request) = incoming.read::<api::PlacePluginRequest>() else {
                    return Ok(());
                };

                shared.place_plugin(
                    request.from,
                    request.plugin_id,
                    request.to,
                    request.insertion.to_chain(),
                    request.position,
                    request.transfer,
                );

                outgoing.write(api::Empty);
            }
            api::Request::SetPluginEnabled => {
                let Some(request) = incoming.read::<api::SetPluginEnabledRequest>() else {
                    return Ok(());
                };

                shared.set_plugin_enabled(request.host, request.plugin_id, request.enabled);

                outgoing.write(api::Empty);
            }
            api::Request::SetPluginInsertion => {
                let Some(request) = incoming.read::<api::SetPluginInsertionRequest>() else {
                    return Ok(());
                };

                // A plugin is in one of the host's two chains; the points that
                // describe a tap relative to a chain do not name a chain to be
                // in, so they are narrowed to the side of the fader they sit on.
                shared.set_plugin_insertion(
                    request.host,
                    request.plugin_id,
                    request.insertion.to_chain(),
                );

                outgoing.write(api::Empty);
            }
            api::Request::SetPluginSetting => {
                let Some(request) = incoming.read::<api::SetPluginSettingRequest>() else {
                    return Ok(());
                };

                shared.set_plugin_setting(
                    request.host,
                    request.plugin_id,
                    request.key,
                    &request.value,
                );

                outgoing.write(api::Empty);
            }
            api::Request::SetPluginSidechain => {
                let Some(request) = incoming.read::<api::SetPluginSidechainRequest>() else {
                    return Ok(());
                };

                shared.set_plugin_sidechain(request.host, request.plugin_id, request.sidechain);

                outgoing.write(api::Empty);
            }
            api::Request::SetPluginOutput => {
                let Some(request) = incoming.read::<api::SetPluginOutputRequest>() else {
                    return Ok(());
                };

                shared.set_plugin_output(request.host, request.plugin_id, request.output);

                outgoing.write(api::Empty);
            }
            api::Request::SetPluginInChain => {
                let Some(request) = incoming.read::<api::SetPluginInChainRequest>() else {
                    return Ok(());
                };

                shared.set_plugin_in_chain(request.host, request.plugin_id, request.in_chain);

                outgoing.write(api::Empty);
            }
            api::Request::SetPluginTap => {
                let Some(request) = incoming.read::<api::SetPluginTapRequest>() else {
                    return Ok(());
                };

                shared.set_plugin_tap(
                    request.host,
                    request.plugin_id,
                    request.output,
                    request.to_port,
                    request.channels,
                );

                outgoing.write(api::Empty);
            }
            api::Request::SetAnalyzerSetting => {
                let Some(request) = incoming.read::<api::SetAnalyzerSettingRequest>() else {
                    return Ok(());
                };

                shared.set_analyzer_setting(
                    self.client.index(),
                    request.view_id,
                    request.target,
                    request.insertion,
                    request.key,
                    &request.value,
                );

                outgoing.write(api::Empty);
            }
            api::Request::RemoveAnalyzerView => {
                let Some(request) = incoming.read::<api::RemoveAnalyzerViewRequest>() else {
                    return Ok(());
                };

                shared.remove_analyzer_view(self.client.index(), request.view_id);

                outgoing.write(api::Empty);
            }
            api::Request::SetPluginOutView => {
                let Some(request) = incoming.read::<api::SetPluginOutViewRequest>() else {
                    return Ok(());
                };

                shared.set_plugin_out_view(
                    self.client.index(),
                    request.view_id,
                    request.host,
                    request.plugin_id,
                );

                outgoing.write(api::Empty);
            }
            api::Request::RemovePluginOutView => {
                let Some(request) = incoming.read::<api::RemovePluginOutViewRequest>() else {
                    return Ok(());
                };

                shared.remove_plugin_out_view(self.client.index(), request.view_id);

                outgoing.write(api::Empty);
            }
            api::Request::SetConfig => {
                let Some(request) = incoming.read::<api::SetConfigRequest>() else {
                    return Ok(());
                };

                // **Dropped where this client has already written past it.**
                // Two writes to one key are two tasks and are applied in no
                // order anyone promised, so the older can land last and leave
                // the desk holding a value the browser has moved past -- which
                // nothing reports back, the write being attributed. See
                // `api::SetConfigRequest::seq`.
                if !shared.config_write_is_current(
                    self.client.index(),
                    request.scope,
                    request.key,
                    request.seq,
                ) {
                    outgoing.write(api::Empty);
                    return Ok(());
                }

                // Nothing left to validate here: a value that arrived is a
                // value that decoded, where a payload used to be text somebody
                // had to check was JSON before it could be let near the flush.
                match request.scope {
                    api::ConfigScope::Global => {
                        // **A controller's ports follow the row that asks for
                        // them.** Naming a controller, or switching its motors
                        // on, is a config write like any other; what it means
                        // for the desk is a port made or unmade, and that is
                        // the server's because a port's identifier is — on the
                        // way in as well, which is what `set_controller_config`
                        // is for.
                        match api::Controller::id_of(&request.key) {
                            Some(id) => {
                                shared.set_controller_config(id, request.value);
                                shared.reconcile_controller_ports();
                            }
                            None => shared.set_config(request.key, request.value),
                        }
                    }
                    // Written to the session this socket is in rather than to
                    // one it names: a client can only ever rearrange the controller
                    // it is looking through. One that has joined nothing has
                    // nowhere to put it.
                    api::ConfigScope::Session => {
                        if let Some(session_id) = self.client.session() {
                            shared.set_session_setting(session_id, request.key, request.value);
                        }
                    }
                }

                outgoing.write(api::Empty);
            }
            api::Request::RemoveConfig => {
                let Some(request) = incoming.read::<api::RemoveConfigRequest>() else {
                    return Ok(());
                };

                // A removal is a write to the key like any other; see
                // `SetConfig` above.
                if !shared.config_write_is_current(
                    self.client.index(),
                    request.scope,
                    request.key,
                    request.seq,
                ) {
                    outgoing.write(api::Empty);
                    return Ok(());
                }

                match request.scope {
                    api::ConfigScope::Global => {
                        // **A controller takes its ports with it, and the desk
                        // is what takes them.** They are the desk's to make and
                        // so the desk's to unmake: a browser doing it would
                        // have to know which ports they were, and the row it is
                        // holding is whatever it had when the press was made.
                        // See `set_controller_config`, where the same staleness
                        // cost three ports for one controller.
                        if let Some(id) = api::Controller::id_of(&request.key) {
                            shared.retire_controller_ports(id);
                        }

                        shared.remove_config(request.key);
                    }
                    // The session this socket is in, exactly as a write is; see
                    // `SetConfig`.
                    api::ConfigScope::Session => {
                        if let Some(session_id) = self.client.session() {
                            shared.remove_session_setting(session_id, request.key);
                        }
                    }
                }

                outgoing.write(api::Empty);
            }
            // Asked for rather than broadcast; see `crate::raw`. A row that is
            // not there is answered rather than refused: the window showing a
            // strip somebody else has just removed says so, where an error would
            // leave it drawing the rows it had.
            api::Request::RawConfig => {
                let Some(request) = incoming.read::<api::RawConfigRequest>() else {
                    return Ok(());
                };

                let entries = crate::raw::entries(&shared, self.client.session(), request.target);

                outgoing.write(api::RawConfigResponse {
                    present: entries.is_some(),
                    entries: entries.unwrap_or_default(),
                });
            }
            api::Request::AddSession => {
                let Some(api::AddSessionRequest) = incoming.read::<api::AddSessionRequest>() else {
                    return Ok(());
                };

                let session_id = shared.add_session();
                outgoing.write(api::AddSessionResponse { session_id });
            }
            api::Request::SetSessionConfig => {
                let Some(request) = incoming.read::<api::SetSessionConfigRequest>() else {
                    return Ok(());
                };

                shared.set_session_config(request.session_id, request.key, request.value);

                outgoing.write(api::Empty);
            }
            // The one write that names a session other than this socket's, and
            // the reason it may: what crosses is one arrangement under an
            // identifier the server settles, not any key a client can spell.
            api::Request::SendToSession => {
                let Some(request) = incoming.read::<api::SendToSessionRequest>() else {
                    return Ok(());
                };

                let landed =
                    shared.send_to_session(request.session_id, request.item, request.value);

                outgoing.write(api::SendToSessionResponse { landed });
            }
            api::Request::RemoveSession => {
                let Some(request) = incoming.read::<api::RemoveSessionRequest>() else {
                    return Ok(());
                };

                shared.remove_session(request.session_id);
                outgoing.write(api::Empty);
            }
            api::Request::JoinSession => {
                let Some(request) = incoming.read::<api::JoinSessionRequest>() else {
                    return Ok(());
                };

                // Queued back at this client rather than acted on here: what a
                // session is showing goes out over this socket, and only the
                // event loop is holding it.
                self.client
                    .send(ClientEvent::JoinSession(request.session_id));

                outgoing.write(api::Empty);
            }
            api::Request::ForceQuantum => {
                let Some(request) = incoming.read::<api::ForceQuantumRequest>() else {
                    return Ok(());
                };

                // Clamped to what livemix can mix, the same as a stored wanted
                // quantum is: a graph forced past that would hand every cycle a
                // block the mixer has no buffers for.
                let quantum = request.quantum.map(|quantum| {
                    quantum.clamp(api::GraphConfig::MIN_QUANTUM, api::GraphConfig::MAX_QUANTUM)
                });

                // And the rate to what is worth asking any machine for, which is
                // the same bound `GraphConfig` holds a stored one to. Clamped
                // here as well because a request is not a stored setting: nothing
                // it carries has been through `GraphConfig::decode`.
                let rate = request
                    .rate
                    .map(|rate| rate.clamp(api::GraphConfig::MIN_RATE, api::GraphConfig::MAX_RATE));

                shared.force_clock(quantum, rate);
                outgoing.write(api::Empty);
            }
            // Nothing is read from the request, because there is nothing in it:
            // a panic has no target and no degree. See `api::MidiPanicRequest`.
            api::Request::MidiPanic => {
                shared.midi_panic();
                outgoing.write(api::Empty);
            }
            api::Request::SetMidiLearn => {
                let Some(request) = incoming.read::<api::SetMidiLearnRequest>() else {
                    return Ok(());
                };

                match request.control {
                    Some(control) => shared.arm_midi_learn(control, request.binding),
                    None => shared.disarm_midi_learn(),
                }

                outgoing.write(api::Empty);
            }
            api::Request::SetAutostart => {
                let Some(request) = incoming.read::<api::SetAutostartRequest>() else {
                    return Ok(());
                };

                // Nothing is broadcast here: what was asked for is not true until the
                // platform says so, and the poll in `run` reads that back for every
                // socket.
                if let Some(autostart) = &self.autostart
                    && let Err(error) = autostart.set(request.enabled).await
                {
                    tracing::warn!("Failed to set autostart to {}: {error}", request.enabled);
                }

                outgoing.write(api::Empty);
            }
            api::Request::Restart => {
                if incoming.read::<api::RestartRequest>().is_none() {
                    return Ok(());
                }

                // Answered before it is acted on, and acted on by the
                // application rather than here: this socket is one of the
                // things that goes, so a reply written after the shutdown had
                // started would be a reply nothing was left to send.
                outgoing.write(api::Empty);

                tracing::info!("Restart requested by a client");
                self.stopping.ask(crate::Exit::Restart);
            }
            api::Request::OpenLogs => {
                if incoming.read::<api::OpenLogsRequest>().is_none() {
                    return Ok(());
                }

                // On the server's machine, which is the only one that has the folder.
                // A page open elsewhere reads the path out of `ServerEvent::logs`
                // instead; nothing here can tell the two apart.
                if let Some(dir) = crate::logging::directory() {
                    browser::reveal(&dir);
                }

                outgoing.write(api::Empty);
            }
            api::Request::Logs => {
                let Some(request) = incoming.read::<api::LogsRequest>() else {
                    return Ok(());
                };

                // Straight out of the subscriber's own ring: nothing about the
                // log is part of the model, so this is the one request answered
                // without shared state being touched at all.
                outgoing.write(crate::logging::since(request.after));
            }
            api::Request::MidiMonitor => {
                let Some(request) = incoming.read::<api::MidiMonitorRequest>() else {
                    return Ok(());
                };

                // Asked for rather than broadcast, like the log above it and
                // unlike the model: a controller running a clock is forty messages
                // a second, and pushing those to every connected browser to be
                // dropped is the wire carrying a diagnostic nothing asked for.
                outgoing.write(shared.midi_monitor(request.after));
            }
            api::Request::ClearMidiMonitor => {
                let Some(api::ClearMidiMonitorRequest) =
                    incoming.read::<api::ClearMidiMonitorRequest>()
                else {
                    return Ok(());
                };

                // Answered with where the numbering now stands, so the window
                // that asked can go on from there rather than asking for
                // everything again and being told it missed all of it.
                outgoing.write(api::ClearMidiMonitorResponse {
                    next: shared.clear_midi_monitor(),
                });
            }
            api::Request::ClearControllerState => {
                let Some(request) = incoming.read::<api::ClearControllerStateRequest>() else {
                    return Ok(());
                };

                // No answer worth carrying: the ring is untouched, so the
                // numbering has not moved and there is nothing for the window
                // to go on from. What it asked for is read back on the next
                // poll like everything else in this window.
                shared.clear_controller_state(request.subject);
                outgoing.write(api::Empty);
            }
            // **The takes the reaping pass set aside, and the two ways to be
            // rid of them.** Off the disk each time rather than out of a cache:
            // the list is read while somebody is working out what happened to a
            // recording, so what it must not do is disagree with the directory.
            api::Request::RetiredTakes => {
                if incoming.read::<api::RetiredTakesRequest>().is_none() {
                    return Ok(());
                }

                let files = shared.track_files();
                let directory = files.directory().to_owned();
                let storage = files.storage.clone();

                let takes = blocking::spawn("retired-takes", move || {
                    crate::tracks::retired::list(&*storage, &directory)
                })
                .await??;

                outgoing.write(api::RetiredTakesResponse {
                    directory: files.directory().display().to_string(),
                    takes,
                });
            }
            api::Request::RemoveRetiredTake => {
                let Some(request) = incoming.read::<api::RemoveRetiredTakeRequest>() else {
                    return Ok(());
                };

                let files = shared.track_files();
                let directory = files.directory().to_owned();
                let storage = files.storage.clone();
                let file = request.file.to_owned();

                blocking::spawn("remove-retired-take", move || {
                    crate::tracks::retired::remove(&*storage, &directory, &file)
                })
                .await??;

                outgoing.write(api::Empty);
            }
            api::Request::RemoveRetiredTakes => {
                if incoming.read::<api::RemoveRetiredTakesRequest>().is_none() {
                    return Ok(());
                }

                let files = shared.track_files();
                let directory = files.directory().to_owned();
                let storage = files.storage.clone();

                blocking::spawn("remove-retired-takes", move || {
                    crate::tracks::retired::remove_all(&*storage, &directory)
                })
                .await??;

                outgoing.write(api::Empty);
            }
            api::Request::AddGraphLink => {
                let Some(request) = incoming.read::<api::AddGraphLinkRequest>() else {
                    return Ok(());
                };

                shared.add_graph_link(request.port, request.channel, request.rule);
                outgoing.write(api::Empty);
            }
            api::Request::SetGraphLinkRule => {
                let Some(request) = incoming.read::<api::SetGraphLinkRuleRequest>() else {
                    return Ok(());
                };

                shared.set_graph_link_rule(request.id, request.rule);
                outgoing.write(api::Empty);
            }
            api::Request::RemoveGraphLink => {
                let Some(request) = incoming.read::<api::RemoveGraphLinkRequest>() else {
                    return Ok(());
                };

                shared.remove_graph_link(request.id);
                outgoing.write(api::Empty);
            }
            api::Request::ReapplyGraphLink => {
                let Some(request) = incoming.read::<api::ReapplyGraphLinkRequest>() else {
                    return Ok(());
                };

                shared.reapply_graph_link(request.id);
                outgoing.write(api::Empty);
            }
            api::Request::SetGraphLinkEnabled => {
                let Some(request) = incoming.read::<api::SetGraphLinkEnabledRequest>() else {
                    return Ok(());
                };

                shared.set_graph_link_enabled(request.id, request.enabled);
                outgoing.write(api::Empty);
            }
            api::Request::SetStripRecord => {
                let Some(request) = incoming.read::<api::SetStripRecordRequest>() else {
                    return Ok(());
                };

                // Arming the strip arms every lane recording it, and makes one
                // if there are none — all of which is `set_strip_record`'s,
                // because it is one question about one channel and answering
                // half of it here is how the two halves came to disagree.
                shared.set_strip_record(request.target, request.record);
                outgoing.write(api::Empty);
            }
            api::Request::AddTrack => {
                let Some(request) = incoming.read::<api::AddTrackRequest>() else {
                    return Ok(());
                };

                shared.add_track(request.target, request.insertion);
                outgoing.write(api::Empty);
            }
            api::Request::SetTrackConfig => {
                let Some(request) = incoming.read::<api::SetTrackConfigRequest>() else {
                    return Ok(());
                };

                shared.set_track_config(request.track_id, request.key, request.value);
                outgoing.write(api::Empty);
            }
            api::Request::SetTrackTap => {
                let Some(request) = incoming.read::<api::SetTrackTapRequest>() else {
                    return Ok(());
                };

                shared.set_track_tap(
                    request.track_id,
                    request.target,
                    request.insertion,
                    request.channels,
                );
                outgoing.write(api::Empty);
            }
            api::Request::SetTrackFeed => {
                let Some(request) = incoming.read::<api::SetTrackFeedRequest>() else {
                    return Ok(());
                };

                shared.set_track_feed(request.track_id, request.feed);
                outgoing.write(api::Empty);
            }
            api::Request::SetTrackFold => {
                let Some(request) = incoming.read::<api::SetTrackFoldRequest>() else {
                    return Ok(());
                };

                shared.set_track_fold(request.track_id, request.fold);
                outgoing.write(api::Empty);
            }
            api::Request::SetTrackArm => {
                let Some(request) = incoming.read::<api::SetTrackArmRequest>() else {
                    return Ok(());
                };

                shared.set_track_arm(request.track_id, request.armed);
                outgoing.write(api::Empty);
            }
            api::Request::SetTrackState => {
                let Some(request) = incoming.read::<api::SetTrackStateRequest>() else {
                    return Ok(());
                };

                shared.set_track_state(
                    request.track_id,
                    request.gain,
                    request.muted,
                    request.soloed,
                );
                outgoing.write(api::Empty);
            }
            api::Request::SetSnippetMute => {
                let Some(request) = incoming.read::<api::SetSnippetMuteRequest>() else {
                    return Ok(());
                };

                shared.set_snippet_mute(request.snippet_id, request.muted);
                outgoing.write(api::Empty);
            }
            api::Request::RemoveTrack => {
                let Some(request) = incoming.read::<api::RemoveTrackRequest>() else {
                    return Ok(());
                };

                shared.remove_track(request.track_id);
                outgoing.write(api::Empty);
            }
            api::Request::ReorderTrack => {
                let Some(request) = incoming.read::<api::ReorderTrackRequest>() else {
                    return Ok(());
                };

                shared.reorder_track(request.track_id, request.delta);
                outgoing.write(api::Empty);
            }
            api::Request::MoveSnippet => {
                let Some(request) = incoming.read::<api::MoveSnippetRequest>() else {
                    return Ok(());
                };

                shared.move_snippet(request.snippet_id, request.at, request.track_id);
                outgoing.write(api::Empty);
            }
            api::Request::CutSnippet => {
                let Some(request) = incoming.read::<api::CutSnippetRequest>() else {
                    return Ok(());
                };

                shared.cut_snippet(request.snippet_id, request.at);
                outgoing.write(api::Empty);
            }
            api::Request::JoinSnippets => {
                let Some(request) = incoming.read::<api::JoinSnippetsRequest>() else {
                    return Ok(());
                };

                shared.join_run(&request.snippets, request.shape);
                outgoing.write(api::Empty);
            }
            api::Request::PartSnippet => {
                let Some(request) = incoming.read::<api::PartSnippetRequest>() else {
                    return Ok(());
                };

                shared.part_snippet(request.snippet_id);
                outgoing.write(api::Empty);
            }
            api::Request::ShapeSnippet => {
                let Some(request) = incoming.read::<api::ShapeSnippetRequest>() else {
                    return Ok(());
                };

                shared.shape_snippet(
                    request.snippet_id,
                    request.part as usize,
                    request.shape,
                    request.fade,
                );
                outgoing.write(api::Empty);
            }
            api::Request::FadeSnippet => {
                let Some(request) = incoming.read::<api::FadeSnippetRequest>() else {
                    return Ok(());
                };

                shared.fade_snippet(
                    request.snippet_id,
                    request.part as usize,
                    request.tail,
                    request.frames,
                );

                outgoing.write(api::Empty);
            }
            api::Request::SlidePart => {
                let Some(request) = incoming.read::<api::SlidePartRequest>() else {
                    return Ok(());
                };

                shared.slide_part(request.snippet_id, request.part as usize, request.start);
                outgoing.write(api::Empty);
            }
            api::Request::RemoveSnippet => {
                let Some(request) = incoming.read::<api::RemoveSnippetRequest>() else {
                    return Ok(());
                };

                shared.remove_snippet(request.snippet_id);
                outgoing.write(api::Empty);
            }
            api::Request::SetTransport => {
                let Some(request) = incoming.read::<api::SetTransportRequest>() else {
                    return Ok(());
                };

                shared.set_transport(request.command);
                outgoing.write(api::Empty);
            }
            api::Request::ResizeSnippet => {
                let Some(request) = incoming.read::<api::ResizeSnippetRequest>() else {
                    return Ok(());
                };

                shared.resize_snippet(request.snippet_id, request.at, request.offset, request.len);
                outgoing.write(api::Empty);
            }
            api::Request::Undo => {
                let Some(request) = incoming.read::<api::UndoRequest>() else {
                    return Ok(());
                };

                if request.redo {
                    shared.redo();
                } else {
                    shared.undo();
                }

                outgoing.write(api::Empty);
            }
            api::Request::CopySnippet => {
                let Some(request) = incoming.read::<api::CopySnippetRequest>() else {
                    return Ok(());
                };

                shared.copy_snippet(request.snippet_id, request.at, request.track_id);
                outgoing.write(api::Empty);
            }
            api::Request::ReorderSnippet => {
                let Some(request) = incoming.read::<api::ReorderSnippetRequest>() else {
                    return Ok(());
                };

                shared.reorder_snippet(request.snippet_id, request.delta);
                outgoing.write(api::Empty);
            }
            api::Request::SnippetPeaks => {
                let Some(request) = incoming.read::<api::SnippetPeaksRequest>() else {
                    return Ok(());
                };

                outgoing.write(snippet_peaks(&shared, &self.peaks, &request).await);
            }
            api::Request::Unknown(_) => {}
        }

        Ok(())
    }
}

/// **One take's waveform, over the stretch the lane asked about.**
///
/// The stretch is the request's and not the desk's. A connection's requests are
/// handled a task each and in no particular order, so the resize that prompted
/// this ask may not have been applied when this runs -- and reading the take's
/// placement here would then answer about where the take was *before* the
/// gesture. The lane knows what it is drawing; taking its word is what makes the
/// answer about a question rather than about a moment. Everything the lane
/// cannot know -- which file, in what format, whether it is still being written
/// -- is still the desk's.
///
/// A take that has gone, or one with nothing summarised yet, answers an empty
/// waveform rather than an error: it is still there, still placed and still
/// removable. The bucket is the one that was asked for, resolved as a real
/// answer resolves it, since a client compares the two and starts again when
/// they differ.
async fn snippet_peaks(
    shared: &crate::shared::SharedState<'_>,
    cache: &crate::tracks::peaks::Cache,
    request: &api::SnippetPeaksRequest,
) -> api::SnippetPeaksResponse {
    let from = request.from as usize;

    // `0` is the end of the take, which is what a lane drawing a short one asks
    // for and what the growth of a take being recorded is followed with.
    let to = match request.to {
        0 => usize::MAX,
        to => to as usize,
    };

    let want = request.bucket;

    // Two sources and no third: a take still being written has its waveform in
    // shared state, and everything else is the disk through `tracks::peaks::Cache`.
    let answer = match shared.snippet_placement(request.snippet_id, request.part as usize) {
        Some(placement) if placement.recording => {
            // A take being written starts at the beginning of its own recording,
            // so the bucket it begins at is the one it was asked from -- and its
            // stretch is not something a resize can be racing, since it is being
            // written rather than edited.
            shared.live_peaks(request.snippet_id, want, from, to).map(
                |(bucket, channels, min, max)| {
                    let origin = from as u64 * u64::from(bucket.max(1));
                    (bucket, channels, origin, min, max)
                },
            )
        }
        Some(placement) => {
            let files = shared.track_files();

            let placement = crate::shared::Placement {
                offset: request.offset,
                len: request.len,
                ..placement
            };

            cache
                .window(
                    files.storage.clone(),
                    files.directory(),
                    &placement,
                    want,
                    from,
                    to,
                )
                .await
                .map(|window| {
                    (
                        window.bucket,
                        window.channels,
                        window.origin,
                        window.min,
                        window.max,
                    )
                })
        }
        // **The part is not there yet, so read the recording the ask names.**
        //
        // A join and the peaks asks that follow it are separate requests, and the
        // runtime polls the last-spawned first -- so the ask for the newest part
        // can land on a desk that has not applied the join. That answered empty,
        // and an empty answer draws flat and sticks: the lane records the ask as
        // made and does not repeat it.
        //
        // A part is a recording and a stretch of it, and the request carries
        // both. This is the same move the stretch itself was carried for: answer
        // the question rather than the moment.
        None => match shared.recording_placement(request.recording_id, request.offset, request.len)
        {
            None => None,
            Some(placement) => {
                let files = shared.track_files();

                cache
                    .window(
                        files.storage.clone(),
                        files.directory(),
                        &placement,
                        want,
                        from,
                        to,
                    )
                    .await
                    .map(|window| {
                        (
                            window.bucket,
                            window.channels,
                            window.origin,
                            window.min,
                            window.max,
                        )
                    })
            }
        },
    };

    let (bucket, channels, origin, min, max) = answer.unwrap_or_else(|| {
        use crate::tracks::file::{PEAK_BUCKET, level_for};

        let bucket = PEAK_BUCKET
            .checked_shl(level_for(PEAK_BUCKET, want) as u32)
            .unwrap_or(u32::MAX);

        (bucket, 0, 0, Vec::new(), Vec::new())
    });

    api::SnippetPeaksResponse {
        bucket,
        channels,
        first: request.from,
        origin,
        min,
        max,
    }
}

#[cfg(test)]
mod tests {
    use super::Export;

    /// **A waveform answers about the stretch that was asked for, not the one
    /// the desk happens to be holding.**
    ///
    /// A connection's requests are handled a task each and in no order anyone
    /// promised: `musli_web`'s `handle_request` spawns per request, and a
    /// multi-threaded runtime polls the *later* spawn first out of its LIFO
    /// slot. So a resize and the waveform ask the lane sends straight after it
    /// are routinely applied the other way round, and the answer then describes
    /// the take as it was before the gesture. The lane draws it faithfully, sees
    /// its own ask already recorded, and never asks again -- which is a take
    /// that keeps its old drawing through every resize.
    ///
    /// The race is what makes this expensive to see and cheap to state: the
    /// stale placement is simply *given* here. The browser suite cannot express
    /// it at all -- `e2e`'s harness runs the desk on a `new_current_thread`
    /// runtime, which polls spawned tasks in order and always applies the resize
    /// first.
    #[tokio::test]
    async fn a_waveform_answers_about_the_stretch_that_was_asked_for() {
        use crate::shared::Shared;
        use crate::storage::Memory;
        use crate::tracks::file::{self, PeakWriter};
        use crate::tracks::peaks::Cache;

        const RATE: u64 = 44_100;
        const BUCKET: u32 = 64;
        const DIRECTORY: &str = "/takes";

        let config = crate::config::Config::new();
        let shared = Shared::from_config(&config).expect("a desk");
        let state = shared.shared();

        let memory = std::sync::Arc::new(Memory::new());
        let storage: std::sync::Arc<dyn crate::Storage> = memory.clone();

        state.set_storage(storage);
        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        // A summary for the whole recording, so that what comes back is decided
        // by the stretch asked for rather than by what has been written.
        let mut writer = PeakWriter::new(1);

        for frame in 0..RATE {
            let ramp = ((frame % 2_000) as f32 / 1_000.0) - 1.0;
            writer.push(&[ramp]);
        }

        let peaks = writer.finish();

        let track_id = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane to put it on");

        let recording_id = api::RecordingId::random();
        let started = 0;

        let imported = crate::tracks::import::Imported {
            rate: RATE as u32,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: RATE,
        };

        let snippet_id = state
            .import_recording(recording_id, track_id, 0, &imported, started)
            .expect("a take on the lane");

        file::store_peaks(
            &*memory,
            std::path::Path::new(DIRECTORY),
            &file::stem(started, recording_id),
            &peaks,
        )
        .expect("a summary on the disk");

        // **The take as the desk still has it**, which is the state the racing
        // resize has not yet reached: a short take at the head of the recording.
        let short = 6_400u64;
        state.resize_snippet(snippet_id, 0, 0, short);

        // **And the take as the lane has it**, which is what the lane is drawing
        // and therefore what it asks about: the same take, grown.
        let grown = 12_800u64;

        let request = api::SnippetPeaksRequest {
            snippet_id,
            part: 0,
            recording_id,
            offset: 0,
            len: grown,
            from: 0,
            to: (grown / u64::from(BUCKET)) as u32,
            bucket: BUCKET,
        };

        let cache = Cache::default();
        let answer = super::snippet_peaks(&state, &cache, &request).await;

        let covered = answer.origin + answer.min.len() as u64 * u64::from(answer.bucket.max(1));

        assert!(
            covered >= grown,
            "the lane asked about {grown} frames and was answered {covered}, which \
             is the take as the desk still had it -- so the drawing it makes has \
             no points across the stretch it was resized into"
        );
    }

    /// **Both parts of a crossfade answer with their own waveform.**
    ///
    /// Reported by the user: the composite drawing is wrong and one of the two
    /// is drawn as a solid line. A solid line is what the lane draws for *no
    /// peaks at all* -- `snippet_peaks` answers an empty summary where it can
    /// find no placement -- so the question is whether the second part is
    /// answered at all, and about the right recording.
    #[tokio::test]
    async fn both_parts_of_a_crossfade_answer_with_their_own_waveform() {
        use crate::shared::Shared;
        use crate::storage::Memory;
        use crate::tracks::file::{self, PeakWriter};
        use crate::tracks::peaks::Cache;

        const RATE: u64 = 44_100;
        const BUCKET: u32 = 64;
        const DIRECTORY: &str = "/takes";

        let config = crate::config::Config::new();
        let shared = Shared::from_config(&config).expect("a desk");
        let state = shared.shared();

        let memory = std::sync::Arc::new(Memory::new());
        let storage: std::sync::Arc<dyn crate::Storage> = memory.clone();

        state.set_storage(storage);
        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let track_id = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane to put it on");

        let imported = crate::tracks::import::Imported {
            rate: RATE as u32,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: RATE,
        };

        // **Two recordings, told apart by what is in them.** One ramps and one
        // is a steady tone, so an answer that came from the wrong file is a
        // different shape rather than merely a different length.
        let mut takes = Vec::new();

        for (index, at) in [(0u64, 0u64), (1, RATE / 2)] {
            let mut writer = PeakWriter::new(1);

            for frame in 0..RATE {
                let value = match index {
                    0 => ((frame % 2_000) as f32 / 1_000.0) - 1.0,
                    _ => 0.5,
                };

                writer.push(&[value]);
            }

            let recording_id = api::RecordingId::random();
            let started = index;

            let snippet_id = state
                .import_recording(recording_id, track_id, at, &imported, started)
                .expect("a take on the lane");

            file::store_peaks(
                &*memory,
                std::path::Path::new(DIRECTORY),
                &file::stem(started, recording_id),
                &writer.finish(),
            )
            .expect("a summary on the disk");

            takes.push(snippet_id);
        }

        // Joined, so what stands on the lane is one take of two parts that
        // overlap -- which is what a crossfade is.
        let joined = state
            .join_snippets(takes[1], takes[0], api::FadeShape::default())
            .expect("the two takes joined");

        let parts = {
            let tracks = state.tracks().lock();
            let snippet = tracks
                .values()
                .find_map(|t| t.snippets.get(&joined))
                .expect("the joined take");

            snippet.parts.clone()
        };

        assert_eq!(parts.len(), 2, "the join did not make a take of two parts");

        let cache = Cache::default();

        // **Each part, asked for the way the lane asks**: about its own stretch
        // of its own recording.
        for (at, part) in parts.iter().enumerate() {
            let request = api::SnippetPeaksRequest {
                snippet_id: joined,
                part: at as u32,
                recording_id: part.recording_id,
                offset: part.offset,
                len: part.len,
                from: 0,
                to: (part.len / u64::from(BUCKET)) as u32,
                bucket: BUCKET,
            };

            let answer = super::snippet_peaks(&state, &cache, &request).await;

            assert!(
                !answer.min.is_empty() && answer.channels > 0,
                "part {at} of the crossfade was answered with nothing, which is \
                 the solid line the lane draws for a take it has no peaks for"
            );
        }

        // **And a part the desk has not got yet is answered all the same.**
        //
        // A join is one request and the peaks asks that follow it are others, and
        // the runtime polls the last-spawned task first -- so the ask for the
        // newest part of a joined take can reach a desk that has not applied the
        // join. The part is not there, and what came back was an empty waveform:
        // a flat line, always on the last take of the run, and a sticky one,
        // since the lane records the ask as made and does not repeat it.
        //
        // A part is a recording and a stretch of it, and the request carries
        // both, so the disk answers without the take having been rearranged.
        // Asked here for one index past the end, which is the state the race
        // leaves the desk in.
        //
        // **The browser suite cannot see this**: its harness runs the desk on a
        // current-thread runtime, which polls spawned tasks in the order they
        // were spawned, so the join always wins there.
        let beyond = parts.last().expect("a part to name a recording");

        let request = api::SnippetPeaksRequest {
            snippet_id: joined,
            part: parts.len() as u32,
            recording_id: beyond.recording_id,
            offset: beyond.offset,
            len: beyond.len,
            from: 0,
            to: (beyond.len / u64::from(BUCKET)) as u32,
            bucket: BUCKET,
        };

        let answer = super::snippet_peaks(&state, &cache, &request).await;

        assert!(
            answer.channels > 0 && !answer.min.is_empty(),
            "a part the desk has not applied yet answered empty, which draws flat"
        );
    }

    /// The export query is two repeated keys, and **that is the whole reason it
    /// is parsed by hand.**
    #[test]
    fn an_export_names_every_track_and_take_asked_for() {
        let a = api::TrackId::new(1);
        let b = api::TrackId::new(2);
        let s = api::SnippetId::new(3);

        let query = format!("track={a}&track={b}&snippet={s}");
        let export = Export::parse(Some(&query));

        assert_eq!(export.tracks, vec![a, b]);
        assert_eq!(export.snippets, vec![s]);
        assert!(!export.is_empty());
    }

    /// Nothing named is nothing to save, and is answered as such rather than as
    /// "everything" — which would make a stray link a bounce of the whole
    /// session.
    #[test]
    fn an_export_naming_nothing_is_empty() {
        assert!(Export::parse(None).is_empty());
        assert!(Export::parse(Some("")).is_empty());
        assert!(Export::parse(Some("track=")).is_empty());
        assert!(Export::parse(Some("nonsense")).is_empty());

        // An identifier this build cannot read names nothing, so it is skipped
        // rather than refused: the rest of the request is still a request.
        let id = api::TrackId::new(7);
        let export = Export::parse(Some(&format!("track=!!!&track={id}")));
        assert_eq!(export.tracks, vec![id]);
    }
}
