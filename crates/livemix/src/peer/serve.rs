//! The socket another livemix arrives on.

use anyhow::Result;
use axum::extract::ws::WebSocket;
use axum::extract::{ConnectInfo, State, WebSocketUpgrade};
use axum::response::Response;
use musli_web::axum08;
use musli_web::ws;
use tokio::time::{MissedTickBehavior, interval};
use tracing::Instrument;

use std::net::SocketAddr;
use std::sync::Arc;

use crate::Shared;
use crate::web::PeerState;

/// Serve one peer socket.
pub(crate) async fn handler(
    ws: WebSocketUpgrade,
    State(state): State<PeerState>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
) -> Response {
    ws.on_upgrade(move |socket| {
        let span = tracing::info_span!("peer", %from);

        async move {
            if let Err(error) = run(socket, state, from).await {
                tracing::warn!(?error, "Peer socket failed");
            }
        }
        .instrument(span)
    })
}

async fn run(socket: WebSocket, state: PeerState, from: SocketAddr) -> Result<()> {
    let PeerState {
        shared,
        engine,
        mut taking,
        mut closed,
    } = state;

    let link = crate::network::LinkId::next();

    let name = Arc::new(parking_lot::Mutex::new(None));
    let sharing = Arc::new(parking_lot::Mutex::new(None));
    let (welcomed_tx, mut welcomed_rx) = tokio::sync::watch::channel(false);
    let asked_fast = Arc::new(parking_lot::Mutex::new(None));

    let mut server = axum08::server(
        socket,
        Handler {
            shared: shared.clone(),
            engine: engine.clone(),
            link,
            name: name.clone(),
            sharing: sharing.clone(),
            welcomed: welcomed_tx,
            fast: asked_fast.clone(),
            taking: taking.clone(),
        },
    )
    .connect()
    .await?;

    let mut runs = crate::network::Runs::default();
    let mut run = Vec::new();
    let mut ticks = interval(super::link::SEND_INTERVAL);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);

    let mut beats = interval(crate::network::BEAT);
    beats.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let opened = tokio::time::Instant::now();
    let mut beat = false;

    let watching = shared.shared().peer_config().datagrams.is_some();

    let mut offering = super::offering::Offering::new(link);
    let client = shared.notify_client();

    let mut welcomed = false;
    let mut restate = false;

    let mut clocked = shared.shared().graph_clock_rate();

    let bell = engine.bell(link);
    let mut due = true;

    let mut sending: Option<crate::network::FastSending> = None;

    let mut offered: Option<peer::Fast> = None;

    let mut heard = shared.shared().on_heard();
    let mut telling = shared.shared().on_telling();

    let result = loop {
        if core::mem::take(&mut beat) {
            let quiet = match engine.datagram_since(link) {
                Some(since) => since > crate::network::WINDOW,
                None => opened.elapsed() > crate::network::WINDOW,
            };

            if quiet {
                tracing::warn!("No datagrams arrived; carrying over the control socket");
                sending = None;
            } else if let Some(sending) = sending.as_mut() {
                sending.beat().await;
            }
        }

        if due {
            due = false;

            let asked = *asked_fast.lock();

            if asked != offered {
                offered = asked;

                sending = match asked {
                    Some(fast) => {
                        crate::network::FastSending::open(&from.ip().to_string(), fast).await
                    }
                    None => None,
                };
            }

            if !welcomed && name.lock().is_some() {
                welcomed = true;
                restate = true;
            }

            if welcomed && core::mem::take(&mut restate) {
                let state = shared.shared();

                if let Some(made) = offering.restate(&state, &engine)
                    && server.broadcast(super::offering::wire(made)).is_err()
                {
                    continue;
                }

                if let Some(sharing) = sharing.lock().as_mut() {
                    if let Some(made) = sharing.restate_shared(&state)
                        && server.broadcast(super::sharing::shared_wire(made)).is_err()
                    {
                        continue;
                    }

                    if let Some(wanted) = sharing.restate_wanted(&state)
                        && server
                            .broadcast(super::sharing::wanted_wire(wanted))
                            .is_err()
                    {
                        continue;
                    }
                }
            }

            engine.outgoing(link, &mut runs);

            for run in runs.iter() {
                if let Some(sending) = sending.as_mut()
                    && sending.send(run).await
                {
                    continue;
                }

                if server
                    .broadcast(peer::Frame {
                        stream: run.stream,
                        mine: run.mine,
                        seq: run.seq,
                        messages: &run.messages[..],
                    })
                    .is_err()
                {
                    break;
                }
            }
        }

        tokio::select! {
            result = server.run() => break result.map_err(anyhow::Error::from),
            _ = closed.wait_for(|closed| *closed) => break Ok(()),
            () = client.notified() => {
                while client.next().is_some() {}
                restate = true;
                due = true;
            }
            Ok(()) = taking.changed() => {
                let moved = *taking.borrow_and_update();

                if server.broadcast(peer::Moved).is_err() {
                    break Ok(());
                }

                match moved {
                    Some(port) => tracing::info!(port, "Taking datagrams on a new port; told the caller"),
                    None => tracing::warn!("No longer taking datagrams; told the caller"),
                }
            }
            heard = heard.recv() => {
                let Ok((device, data)) = heard else {
                    continue;
                };

                let seq = sharing.lock().as_mut().and_then(|s| s.says(device));

                let Some(seq) = seq else {
                    continue;
                };

                super::sharing::frame(&mut run, &data);

                if server
                    .broadcast(peer::Says {
                        device: peer::DeviceId::new(device.get()),
                        seq,
                        messages: &run[..],
                    })
                    .is_err()
                {
                    continue;
                }
            }
            telling = telling.recv() => {
                let Ok((device, data)) = telling else {
                    continue;
                };

                let tells = {
                    let state = shared.shared();
                    let mut held = sharing.lock();
                    held.as_mut().and_then(|s| s.tells(&state, device))
                };

                let Some((remote, seq)) = tells else {
                    continue;
                };

                super::sharing::frame(&mut run, &data);

                if server
                    .broadcast(peer::Tells {
                        device: peer::DeviceId::new(remote.get()),
                        seq,
                        messages: &run[..],
                    })
                    .is_err()
                {
                    continue;
                }
            }
            _ = ticks.tick() => {
                due = true;

                let now = shared.shared().graph_clock_rate();

                if now != clocked {
                    clocked = now;
                    restate = true;
                }
            }
            () = bell.notified() => due = true,
            Ok(()) = welcomed_rx.changed() => due = true,
            _ = beats.tick(), if sending.is_some() && watching => beat = true,
        }
    };

    engine.withdraw(&shared.shared(), link);

    if let Some(sharing) = sharing.lock().as_ref() {
        sharing.gone(&shared.shared());
    }

    result
}

#[derive(Clone)]
struct Handler {
    taking: crate::network::Offer,
    shared: Shared,
    engine: Arc<crate::network::Engine>,
    link: crate::network::LinkId,
    name: Arc<parking_lot::Mutex<Option<String>>>,
    welcomed: tokio::sync::watch::Sender<bool>,
    sharing: Arc<parking_lot::Mutex<Option<super::sharing::Sharing>>>,
    fast: Arc<parking_lot::Mutex<Option<peer::Fast>>>,
}

impl ws::Handler for Handler {
    type Id = peer::Request;
    type Response = Result<()>;

    async fn handle(
        &self,
        id: Self::Id,
        incoming: &mut ws::Incoming<'_>,
        outgoing: &mut ws::Outgoing<'_>,
    ) -> Self::Response {
        match id {
            peer::Request::Greet => {
                let Some(hello) = incoming.read::<peer::Hello>() else {
                    return Ok(());
                };

                let config = self.shared.shared().peer_config();

                let version = match greet(&config, hello.version, hello.key) {
                    Ok(version) => version,
                    Err(refusal) => {
                        tracing::warn!(
                            name = hello.name,
                            theirs = %hello.version,
                            %refusal,
                            "Refused a peer"
                        );

                        outgoing.write(peer::Greeting::Refused(refusal));
                        return Ok(());
                    }
                };

                *self.name.lock() = Some(hello.name.to_owned());

                *self.sharing.lock() = Some(super::sharing::Sharing::new(
                    hello.machine.map(super::machine_of),
                ));

                let name = config.name.unwrap_or_else(super::hostname);
                tracing::info!(name = hello.name, %version, "A peer joined");

                outgoing.write(peer::Greeting::Welcome {
                    version,
                    name: &name,
                    machine: config.machine.map(super::machine),
                });

                let _ = self.welcomed.send(true);
                Ok(())
            }
            peer::Request::Carry => {
                if let Some(frame) = incoming.read::<peer::Frame>() {
                    self.engine.carried(self.link, &frame);
                }

                outgoing.write(peer::Sent);
                Ok(())
            }
            peer::Request::Offering => {
                if let Some(offers) = incoming.read::<peer::Offers>() {
                    let name = self
                        .name
                        .lock()
                        .clone()
                        .unwrap_or_else(|| format!("peer {}", self.link));

                    let machine = self
                        .sharing
                        .lock()
                        .as_ref()
                        .and_then(|sharing| sharing.machine());

                    self.engine.offered_from(
                        &self.shared.shared(),
                        self.link,
                        machine,
                        &name,
                        &offers,
                    );
                }

                outgoing.write(peer::Sent);
                Ok(())
            }
            peer::Request::Sharing => {
                if let Some(advertised) = incoming.read::<peer::Advertised>()
                    && let Some(sharing) = self.sharing.lock().as_mut()
                {
                    sharing.heard(&self.shared.shared(), &advertised);
                }

                outgoing.write(peer::Sent);
                Ok(())
            }
            peer::Request::Subscribing => {
                if let Some(subscribed) = incoming.read::<peer::Subscribed>()
                    && let Some(sharing) = self.sharing.lock().as_mut()
                {
                    sharing.asked(&self.shared.shared(), &subscribed);
                }

                outgoing.write(peer::Sent);
                Ok(())
            }
            peer::Request::Saying => {
                if let Some(says) = incoming.read::<peer::Says>() {
                    let shared = self.shared.shared();

                    if let Some(sharing) = self.sharing.lock().as_mut() {
                        super::sharing::said(&shared, sharing, &says);
                    }
                }

                outgoing.write(peer::Sent);
                Ok(())
            }
            peer::Request::Telling => {
                if let Some(tells) = incoming.read::<peer::Tells>() {
                    let shared = self.shared.shared();

                    if let Some(sharing) = self.sharing.lock().as_mut() {
                        super::sharing::told(&shared, sharing, &tells);
                    }
                }

                outgoing.write(peer::Sent);
                Ok(())
            }
            peer::Request::Datagrams => {
                let mine = *self.taking.borrow();

                let answer = match mine {
                    Some(port) => peer::Fast {
                        port: Some(port),
                        token: self.engine.authorise(self.link),
                    },
                    None => peer::Fast {
                        port: None,
                        token: 0,
                    },
                };

                if let Some(fast) = incoming.read::<peer::Fast>() {
                    *self.fast.lock() = Some(fast);
                }

                outgoing.write(answer);
                Ok(())
            }
            peer::Request::Unknown(_) => Ok(()),
        }
    }
}

/// Whether there is a link, and what it speaks.
fn greet(
    config: &api::PeerConfig,
    version: peer::Version,
    key: &str,
) -> Result<peer::Version, peer::Refusal> {
    if !config.admits(key) {
        return Err(peer::Refusal::Credential);
    }

    peer::VERSION.agree(version).ok_or(peer::Refusal::Version {
        speaks: peer::VERSION,
    })
}

#[cfg(test)]
mod tests {
    use super::greet;

    fn config(key: Option<&str>) -> api::PeerConfig {
        api::PeerConfig {
            key: key.map(str::to_owned),
            name: None,
            machine: None,
            datagrams: None,
            datagram_host: None,
            jitter: 0,
        }
    }

    /// **The key decides whether there is anything to discuss**, and it is asked
    /// first: a caller that has not shown one is not told what this build
    /// speaks, because that is a question they have not earned.
    #[test]
    fn the_key_is_asked_before_the_version() {
        let config = config(Some("hunter2"));
        let theirs = peer::Version {
            major: 99,
            minor: 0,
        };

        assert_eq!(
            greet(&config, theirs, "wrong"),
            Err(peer::Refusal::Credential)
        );

        assert_eq!(
            greet(&config, theirs, "hunter2"),
            Err(peer::Refusal::Version {
                speaks: peer::VERSION
            })
        );
    }

    /// A machine that has not generated a key yet lets nobody in, which is what
    /// makes "not set up" a shut door rather than an open one.
    #[test]
    fn a_machine_with_no_key_refuses_everybody() {
        assert_eq!(
            greet(&config(None), peer::VERSION, ""),
            Err(peer::Refusal::Credential)
        );
    }

    /// And the ordinary case: the right key, a version that agrees, and a link
    /// that speaks the lower of the two minors.
    #[test]
    fn a_key_and_a_version_that_agree_are_a_link() {
        let config = config(Some("hunter2"));

        assert_eq!(greet(&config, peer::VERSION, "hunter2"), Ok(peer::VERSION));

        let older = peer::Version {
            major: peer::VERSION.major,
            minor: 0,
        };

        assert_eq!(greet(&config, older, "hunter2"), Ok(older));
    }
}
