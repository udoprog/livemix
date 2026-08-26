//! The socket another livemix arrives on.
//!
//! `/peer`, beside `/ws` and the two track routes, and speaking [`peer`] rather
//! than [`api`] — the argument for the two protocols being two crates is in
//! `peer`'s own docs, and the shortest form of it is that anything reachable on
//! `/ws` is reachable by a page in a browser, and this is not that.
//!
//! # What answering means
//!
//! Nothing, yet. A greeting is checked and answered, and then the socket sits
//! there: the session, the ports each end offers, and the data mode are all
//! things to be said *after* the two agree they can talk, and none of them
//! exists yet. What is here is the agreement.
//!
//! # A refusal is not a failure
//!
//! The two are told apart on the wire ([`peer::Refusal`]) and must stay told
//! apart everywhere they are shown. A link that cannot reach the far end because
//! the network is out comes back on its own and wants no attention; one refused
//! for a version mismatch or a bad key will never come back and wants a person.

use anyhow::Result;
use axum::extract::ws::WebSocket;
use axum::extract::{State, WebSocketUpgrade};
use axum::response::Response;
use musli_web::axum08;
use musli_web::ws;
use tokio::time::{MissedTickBehavior, interval};
use tracing::Instrument;

use std::sync::Arc;

use crate::Shared;
use crate::web::PeerState;

/// Serve one peer socket.
pub(crate) async fn handler(ws: WebSocketUpgrade, State(state): State<PeerState>) -> Response {
    ws.on_upgrade(move |socket| {
        let span = tracing::info_span!("peer");

        async move {
            if let Err(error) = run(socket, state).await {
                tracing::warn!(?error, "Peer socket failed");
            }
        }
        .instrument(span)
    })
}

async fn run(socket: WebSocket, state: PeerState) -> Result<()> {
    let PeerState {
        shared,
        engine,
        mut closed,
    } = state;

    // This socket's own name for itself, which is what everything it carries is
    // keyed by. **Not a peer**: the end that answered was never configured with
    // one, it was dialled — see `network::LinkId`.
    let link = crate::network::LinkId::next();

    // What the far end called itself, which is also the one signal this loop has
    // that a greeting was accepted: it is set where the welcome is written, and
    // nowhere else. See `Handler::name`.
    let name = Arc::new(parking_lot::Mutex::new(None));
    let sharing = Arc::new(parking_lot::Mutex::new(None));

    let mut server = axum08::server(
        socket,
        Handler {
            shared: shared.clone(),
            engine: engine.clone(),
            link,
            name: name.clone(),
            sharing: sharing.clone(),
        },
    )
    .connect()
    .await?;

    // What this end has to send, on the clock the dialling end sends on. **The
    // same loop seen from the other side**: a websocket's two ends are not the
    // same shape, so what travels one way as a request travels the other as a
    // broadcast — and that is the whole of the difference. See `peer::Carried`.
    let mut runs = Vec::new();
    // Where one device's message is framed as a run of one, reused so that a
    // busy surface does not cost an allocation per press.
    let mut run = Vec::new();
    let mut ticks = interval(super::link::SEND_INTERVAL);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);

    // What this end has to offer, which is this desk's own MIDI ports, and how
    // it hears that one of them moved. Both are per socket, because the
    // numbering is.
    let mut offering = super::offering::Offering::new(link);
    let client = shared.notify_client();

    // **Nothing is offered before a greeting is accepted.** What is on this desk
    // is not a caller's to know until they have shown a key, which is the same
    // reason `greet` checks the credential before it says what this build
    // speaks.
    let mut welcomed = false;
    let mut restate = false;

    // Everything this desk's own devices say, which is what a subscriber is
    // carried. One copy per link, filtered against what that one asked for; see
    // `SharedState::on_heard`.
    let mut heard = shared.shared().on_heard();
    let mut telling = shared.shared().on_telling();

    // **Closed when this server is**, which the router cannot do for it: an
    // upgraded socket runs in a task of its own, so a server that has stopped
    // does not take one with it. Invisible for a browser, since the page goes
    // when the server does — and the opposite of invisible for a peer, which
    // went on being told the link was up long after there was nothing at the
    // other end of it. See `web::Closing`.
    let result = loop {
        tokio::select! {
            result = server.run() => break result.map_err(anyhow::Error::from),
            _ = closed.wait_for(|closed| *closed) => break Ok(()),
            // One of this desk's ports moved, which is the only thing that
            // moves what a machine offers. Drained rather than inspected, for
            // the reason the dialling end drains it.
            () = client.notified() => {
                while client.next().is_some() {}
                restate = true;
            }
            // One of this desk's devices said something, which goes to whoever
            // asked for it. Filtered here rather than at the source, because a
            // broadcast is what an advertisement *is*: one stream, and every
            // link takes what it was asked for.
            heard = heard.recv() => {
                let Ok((device, data)) = heard else {
                    // Lagged, which loses messages rather than holding the desk
                    // up — the only thing a surface's traffic may do — or the
                    // sender is gone, which is livemix stopping.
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
            // And something this desk is telling a device on the far end, which
            // goes only where it holds the claim.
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
                // Checked on the clock rather than woken on, because it happens
                // once and immediately: the greeting is the first message a
                // caller sends, and until it lands there is nothing here to do
                // anyway.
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
                            && server.broadcast(super::sharing::wanted_wire(wanted)).is_err()
                        {
                            continue;
                        }
                    }
                }

                engine.outgoing(link, &mut runs);

                for run in runs.drain(..) {
                    // A socket that has gone is not reported here: `server.run()`
                    // is the arm that says so, and it says it once rather than
                    // once per stream.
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
        }
    };

    // Whatever this socket was carrying belongs to a conversation that has
    // ended: a stream only means anything on the link it was offered on, and the
    // node it appeared as goes with it. **Withdrawn rather than left dimmed**,
    // which is the opposite of what a peer merely being *down* does — this end
    // never configured the far one, so there is no row here for its ports to
    // survive against.
    engine.withdraw(&shared.shared(), link);

    // And what the far end was sharing, which is live: what survives a link is
    // the subscription over here and the flag over there.
    if let Some(sharing) = sharing.lock().as_ref() {
        sharing.gone(&shared.shared());
    }

    result
}

#[derive(Clone)]
struct Handler {
    shared: Shared,
    engine: Arc<crate::network::Engine>,
    /// This socket's own name for itself; see [`crate::network::LinkId`].
    link: crate::network::LinkId,
    /// What the far end called itself in its greeting.
    ///
    /// Learned rather than configured: the end that answered has no row for the
    /// end that dialled, so the only name it has is the one it was told. Behind
    /// a lock because the greeting and the offers are two messages on one
    /// socket, and the handler is shared between them.
    name: Arc<parking_lot::Mutex<Option<String>>>,
    /// What this socket shares and is asked for, made when the greeting lands
    /// and shared with the loop that restates it.
    ///
    /// **One of them per socket, not one per message.** What the far end asked
    /// for has to be remembered to be honoured — nothing is carried for a device
    /// nobody asked for — and so does the run counter, which says whether
    /// anything was lost.
    sharing: Arc<parking_lot::Mutex<Option<super::sharing::Sharing>>>,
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

                // Remembered, because the offers that follow are drawn under
                // it and this is the only place it is ever said.
                *self.name.lock() = Some(hello.name.to_owned());

                // And what it *is*, which is what anything stored against the
                // far machine is keyed by. The end that answered has no row for
                // the end that dialled, so this greeting is the only place it
                // can learn one. See `peer::MachineId`.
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

                Ok(())
            }
            // Signal, from the end that dialled. Answered with nothing, because
            // there is no question in a frame; see `peer::Carry`.
            //
            // A frame that cannot be read is answered anyway rather than left
            // hanging: the far end is waiting before it sends the next run, and
            // a run this build could not decode must not become a link that
            // stops carrying.
            peer::Request::Carry => {
                if let Some(frame) = incoming.read::<peer::Frame>() {
                    self.engine.carried(self.link, &frame);
                }

                outgoing.write(peer::Sent);
                Ok(())
            }
            // What the far end is sending, restated whole. Nothing is answered
            // because there is nothing to answer: an offer is a statement, and
            // what is offered is already leaving.
            peer::Request::Offering => {
                if let Some(offers) = incoming.read::<peer::Offers>() {
                    // What this end calls the machine that dialled, which is
                    // what the patchbay draws its node as. The greeting is where
                    // it said so; until then it is the link's own number, which
                    // is at least stable.
                    let name = self
                        .name
                        .lock()
                        .clone()
                        .unwrap_or_else(|| format!("peer {}", self.link));

                    self.engine
                        .offered_from(&self.shared.shared(), self.link, &name, &offers);
                }

                outgoing.write(peer::Sent);
                Ok(())
            }
            // What the far end shares, and what it wants of what this end
            // shares. Both restated whole and both answered with nothing, for
            // the reason an offer is: neither is a question.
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
            // What a device the far end shares just said, and what a machine
            // driving one of this desk's is telling it. Both keyed by the device
            // rather than by a stream, which is what keeps the identity on them.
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
            // A request from a build that speaks more than this one. Ignored
            // rather than refused: the greeting is what decides whether there is
            // a link, and everything after it is additive by the minor-version
            // rule — so an endpoint this build has never heard of is one the far
            // end will stop asking for once it hears which minor was agreed.
            peer::Request::Unknown(_) => Ok(()),
        }
    }
}

/// Whether there is a link, and what it speaks.
///
/// A function rather than three branches inside the socket, because the socket
/// is a seam a test cannot reach and this is the whole of what the socket
/// decides — the same argument `audio::control::deliver_surfaces` is a function
/// for.
///
/// **The credential is checked before the version**, and the order is the point.
/// Telling somebody who has not shown a key what this build speaks is answering
/// a question they have not earned, and it costs nothing to withhold: the two
/// arrive in one message either way, so nobody who *does* have the key waits a
/// round trip longer for it.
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
        }
    }

    /// **The key decides whether there is anything to discuss**, and it is asked
    /// first: a caller that has not shown one is not told what this build
    /// speaks, because that is a question they have not earned.
    ///
    /// A build that speaks nothing this one does *and* has the wrong key is
    /// refused for the key, which is the whole of what that ordering means from
    /// the outside.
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
