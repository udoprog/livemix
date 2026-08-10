use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Result;
use axum::Router;
use axum::extract::ws::WebSocket;
use axum::extract::{ConnectInfo, State, WebSocketUpgrade};
use axum::response::Response;
use axum::routing::any;
use musli_web::api::ChannelId;
use musli_web::axum08;
use musli_web::ws;
use tokio::net::TcpListener;
use tokio::time::{self, Duration};
use tower_http::cors::{AllowMethods, AllowOrigin, CorsLayer};
use tracing::Instrument;

use crate::shared::{self, ClientEvent};
use crate::{Shared, SharedClient, SpectraFrame};

/// What a websocket is served from: the mixer's own state, and the things
/// alongside it which are not part of the model everyone is sharing.
#[derive(Clone)]
pub(crate) struct WebState {
    shared: Shared,
    /// How to install livemix at login, or `None` on a server which was not
    /// told how to relaunch itself. Autostart is then reported as something
    /// this server cannot change, which is the truth.
    autostart: Option<Arc<autostart::Autostart>>,
    /// Where this process is listening. Fixed for the life of the server, which
    /// is the whole reason the setting behind it needs a restart to apply.
    bound: Arc<Bound>,
    /// How a client asks for that restart.
    stopping: crate::application::Stopping,
    /// Channel identifiers, allocated across every socket rather than per
    /// socket. A channel names one browser for as long as it is connected, which
    /// is what lets a change be reported with where it came from — and so lets
    /// the client that made it recognise its own work instead of every client
    /// having to tell its changes from everyone else's by comparing values.
    channels: ws::Channels,
}

pub(crate) fn common_routes(router: Router, state: WebState) -> Router {
    router.route("/ws", any(handler).with_state(state))
}

/// Where this process is listening, and what it was told to listen on.
///
/// Both halves are wanted, and they are not the same fact: the first is the
/// address a browser is actually connected through, resolved and with the port
/// filled in even when the operating system chose it, and the second is what was
/// *asked for* — which is what a stored setting has to be compared against to
/// know whether it is in force yet.
struct Bound {
    bound: String,
    launched: Option<api::Bind>,
}

/// Set up the server that interacts with livemix.
pub async fn serve(
    shared: Shared,
    autostart: Option<Arc<autostart::Autostart>>,
    launched: Option<api::Bind>,
    stopping: crate::application::Stopping,
    listener: TcpListener,
) -> Result<()> {
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::any())
        .allow_methods(AllowMethods::any());

    let bound = Arc::new(Bound {
        bound: listener.local_addr()?.to_string(),
        launched,
    });

    let router = common_routes(
        Router::new(),
        WebState {
            shared,
            autostart,
            bound: bound.clone(),
            stopping,
            channels: ws::Channels::default(),
        },
    );

    // With `--features bundle` the compiled web frontend is embedded and served,
    // so the binary ships as a single self-contained server. Without it (the
    // development default) only `/ws` is served; `trunk serve` provides the
    // frontend and proxies `/ws` here.
    #[cfg(feature = "bundle")]
    let router = router.fallback(axum::routing::get(crate::bundle::handler));

    let router = router.layer(cors);

    // Worth a line of its own and worth it at `info`: with no stored address
    // livemix listens on a port the operating system picked, so this is the only
    // place the number is written down. Everything else that knows it — the tray
    // menu, the desktop entry, the activation service — opens it for you rather
    // than telling you what it is.
    tracing::info!("Listening on http://{}", bound.bound);

    let service = router.into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, service).await?;
    Ok(())
}

/// The socket, bound to the origin of the change currently being reported.
///
/// [`ws::Server::broadcast_in`] takes the origin per call, which would make
/// attributing a change something every arm of the drain has to remember, and
/// one arm forgetting is a client fighting its own edit. Binding it once instead
/// means an arm cannot forget, including an arm written later.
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
        bound,
        stopping,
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
                ClientEvent::GraphLinkUpdated(id) => {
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
                ClientEvent::GraphLinkRemoved(id) => {
                    server.broadcast(api::StateEvent::GraphLinkRemoved(
                        api::GraphLinkRemovedEvent { id },
                    ))?;
                }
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
                ClientEvent::RuntimeLinksChanged => {
                    let links = shared
                        .runtime_links()
                        .lock()
                        .iter()
                        .map(|rl| api::RuntimeLink {
                            graph_link: rl.graph_link,
                            node: rl.node,
                            node_label: rl.node_label.clone(),
                            port: rl.port,
                            port_name: rl.port_name.clone(),
                            active: rl.active,
                        })
                        .collect();

                    server.broadcast(api::StateEvent::RuntimeLinksUpdated(
                        api::RuntimeLinksEvent { links },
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
                | ClientEvent::ForceQuantum(_) => {
                    // Originated here and addressed to the audio backend, which
                    // is the only client holding a PipeWire connection to act on
                    // it. What came of it arrives as a graph clock update.
                }
            }
        }

        // Control state (gain/mute/solo) arrives via a coalescing dirty flag,
        // not per-change events, so a knob drag doesn't queue up work. On any
        // change re-broadcast current state; the mixer state is small, so a full
        // re-sync per burst is cheap and naturally coalesced.
        //
        // Attributed like everything above it, and this is the one place it
        // matters most: a fader drag is coalesced *because* it moves faster than
        // it can be reported, so a re-sync going back to the browser that caused
        // it restates a gain the hand has already moved past. Whoever asked
        // drops this, exactly as they drop the events in the drain, and their
        // own local copy is what the control is left showing.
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
        value: api::ConfigValue,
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
        value: api::ConfigValue,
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
        payload: String,
        scope: api::ConfigScope,
    ) -> api::StateEvent {
        api::StateEvent::ConfigUpdated(api::ConfigUpdatedEvent {
            key,
            payload,
            scope,
        })
    }

    fn session_config_event(
        session_id: api::SessionId,
        field: api::ConfigField,
        value: api::ConfigValue,
    ) -> api::StateEvent {
        api::StateEvent::SessionConfigUpdated(api::SessionConfigUpdatedEvent {
            session_id,
            key: field.key(),
            value,
        })
    }

    /// Move this socket into a session and state everything it is showing.
    ///
    /// A session nobody has (a browser remembering one from another database,
    /// or one removed while it was being joined) lands on the default rather
    /// than leaving the client looking at nothing.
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
        // arrangement being assembled a window at a time — which is exactly what
        // the surface coming up looked like. Between the join and this the
        // client applies without waking anything.
        server.broadcast(api::StateEvent::SessionStated)?;

        Ok(())
    }

    fn bus_config_event(
        bus_id: api::BusId,
        field: api::ConfigField,
        value: api::ConfigValue,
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
            gain: bus.state.gain,
            balance: bus.balance,
            mute: bus.state.mute,
            solo: bus.state.solo,
            solo_safe: bus.state.solo_safe,
            meter: bus.meter_insertion,
            analyze: bus.analyze,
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

    /// What the graph clock is doing, gathered from the cells the audio backend
    /// publishes into.
    ///
    /// The live quantum and rate are what the last cycle saw; everything else is
    /// what the daemon says it will allow. Zero reads as "no cycle yet" rather
    /// than as a quantum of nothing.
    ///
    /// The audio thread's own priority rides along, which is livemix's rather than
    /// the daemon's, because it is read in the same breath and moves as rarely.
    /// Whether it can be raised *at all* is a fact about the platform and so is a
    /// constant here, not something the shared state has to carry.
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
        }
    }

    /// Whether livemix starts with the session, asked of the platform.
    ///
    /// A server which cannot read it says so rather than saying "off": a toggle
    /// that will not work is worse than one that is not offered, and reporting
    /// the failure this way means a broken installation is announced once and
    /// not once a second.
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
    ///
    /// The addresses are asked of the machine each time rather than worked out
    /// once, because they move: a cable is plugged in, a VPN comes up, a phone
    /// is tethered. It is one `getifaddrs` against a page somebody may have open,
    /// which is the same trade the autostart poll beside it makes.
    fn server_event(bound: &Bound) -> api::ServerEvent {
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
            bound: bound.bound.clone(),
            launched: bound.launched.clone(),
            addresses,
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
            taps: p.taps.clone(),
        })
    }

    async fn run(
        socket: WebSocket,
        client: SharedClient,
        autostart: Option<Arc<autostart::Autostart>>,
        bound: Arc<Bound>,
        stopping: crate::application::Stopping,
        channels: ws::Channels,
    ) -> Result<()> {
        // Channels are allocated across every socket rather than per socket, so
        // an identifier names one browser for the whole server. Without that a
        // change made on one socket could be attributed to a channel that some
        // other socket had handed out the same number for.
        let mut server = axum08::server(
            socket,
            MyHandler {
                client: client.clone(),
                autostart: autostart.clone(),
                stopping,
            },
        )
        .with_channel_allocator(channels);

        client.initialize();
        server.broadcast(api::StateEvent::Connected)?;
        server_updates(&mut server, &client)?;

        // Stated up front rather than waited for: what the graph is running is
        // part of the picture a client needs before it draws anything, and the
        // clock changes far too rarely to be worth a place in the event flow.
        let mut last_clock = graph_clock_event(&client);
        server.broadcast(api::StateEvent::GraphClockUpdated(last_clock.clone()))?;

        // Likewise, and for the same reason it is polled below rather than
        // pushed: nothing inside livemix knows when it changes.
        let mut last_autostart = autostart_event(autostart.as_ref()).await;
        server.broadcast(api::StateEvent::AutostartUpdated(last_autostart))?;

        // Where this server is, which never changes while it runs, beside the
        // addresses it could be moved to, which do. Sent as one message because
        // the page that draws them is one page, and neither half means much
        // without the other: a list of addresses is only a set of choices once
        // you can see which of them is in force.
        let mut last_server = server_event(&bound);
        server.broadcast(api::StateEvent::ServerUpdated(last_server.clone()))?;

        // The whole history, once. Every client gets the same hour — including
        // the part restored from the last run — so a browser opened just now and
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
                    // and missed others — harmless while a window was only cycle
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
                    let event = server_event(&bound);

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

                    server.broadcast(api::SamplesBody {
                        samples: samples.clone(),
                        plugins: plugin_levels.clone(),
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
            }
        }

        Ok(())
    }

    ws.on_upgrade(move |socket: WebSocket| {
        let client = shared.notify_client();
        let span = tracing::info_span!("websocket", ?addr, client.index = client.index());

        let future = async move {
            tracing::trace!("Connection open");

            if let Err(error) = run(socket, client, autostart, bound, stopping, channels).await {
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
        // livemix had decided it, which is the thing that fights their surface.
        let shared = self.client.shared_from(incoming.channel());

        match id {
            api::Request::AddPort => {
                let Some(request) = incoming.read::<api::AddPortRequest>() else {
                    return Ok(());
                };

                shared.add_port(request.direction, request.kind);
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

                shared.add_bus(request.kind);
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
            api::Request::SetConfig => {
                let Some(request) = incoming.read::<api::SetConfigRequest>() else {
                    return Ok(());
                };

                // Config rows promise JSON payloads. Invalid input is ignored
                // here rather than being allowed to fail the persistence loop.
                if serde_json::from_str::<serde_json::Value>(&request.payload).is_ok() {
                    match request.scope {
                        api::ConfigScope::Global => {
                            shared.set_config(request.key, request.payload);
                        }
                        // Written to the session this socket is in rather than
                        // to one it names: a client can only ever rearrange the
                        // surface it is looking through. One that has joined
                        // nothing has nowhere to put it.
                        api::ConfigScope::Session => {
                            if let Some(session_id) = self.client.session() {
                                shared.set_session_setting(
                                    session_id,
                                    request.key,
                                    request.payload,
                                );
                            }
                        }
                    }
                }

                outgoing.write(api::Empty);
            }
            api::Request::RemoveConfig => {
                let Some(request) = incoming.read::<api::RemoveConfigRequest>() else {
                    return Ok(());
                };

                match request.scope {
                    api::ConfigScope::Global => {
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

                shared.force_quantum(quantum);
                outgoing.write(api::Empty);
            }
            api::Request::SetAutostart => {
                let Some(request) = incoming.read::<api::SetAutostartRequest>() else {
                    return Ok(());
                };

                // Nothing is broadcast here. What was asked for is not what is
                // true until the platform says so, and the poll in `run` is
                // already reading that back — for every socket rather than only
                // for the one that asked. A server with nowhere to install
                // itself answers just the same, having already said as much in
                // the state it reported.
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
            api::Request::SetGraphLinkEnabled => {
                let Some(request) = incoming.read::<api::SetGraphLinkEnabledRequest>() else {
                    return Ok(());
                };

                shared.set_graph_link_enabled(request.id, request.enabled);
                outgoing.write(api::Empty);
            }
            api::Request::Unknown(_) => {}
        }

        Ok(())
    }
}
