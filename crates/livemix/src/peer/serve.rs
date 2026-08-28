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
    // **Where the caller actually is**, which is the only address this end will
    // send datagrams to. What a machine says about itself is the one thing on a
    // network most likely to be wrong — behind a NAT, on a second interface, or
    // simply stale — and what it is *reaching this socket from* cannot be.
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

    // This socket's own name for itself, which is what everything it carries is
    // keyed by. **Not a peer**: the end that answered was never configured with
    // one, it was dialled — see `network::LinkId`.
    let link = crate::network::LinkId::next();

    // What the far end called itself, which is also the one signal this loop has
    // that a greeting was accepted: it is set where the welcome is written, and
    // nowhere else. See `Handler::name`.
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

    // What this end has to send, on the clock the dialling end sends on. **The
    // same loop seen from the other side**: a websocket's two ends are not the
    // same shape, so what travels one way as a request travels the other as a
    // broadcast — and that is the whole of the difference. See `peer::Carried`.
    let mut runs = crate::network::Runs::default();
    // Where one device's message is framed as a run of one, reused so that a
    // busy controller does not cost an allocation per press.
    let mut run = Vec::new();
    let mut ticks = interval(super::link::SEND_INTERVAL);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);

    // The fast path's own clock; see the dialling end for what it is for. This
    // end cannot *ask* for the path to be withdrawn — a websocket's answering
    // end has no question to ask — so what it does when nothing arrives is stop
    // sending, which makes the far end's own watch fire and withdraw both.
    let mut beats = interval(crate::network::BEAT);
    beats.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let opened = tokio::time::Instant::now();
    let mut beat = false;

    // Whether this end takes datagrams at all, and so whether there is anything
    // for the watch to be watching for.
    let watching = shared.shared().peer_config().datagrams.is_some();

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

    // What this desk was last clocked at; see the dialling end for why this is
    // compared rather than waited for.
    let mut clocked = shared.shared().graph_clock_rate();

    // This link's own bell; see `Engine::ring`. The same mechanism the dialling
    // end has, because which end of a websocket a link is on says nothing about
    // how promptly it should send.
    let bell = engine.bell(link);
    // Whether the clock has come round; see the loop below for why the work it
    // asks for is not done in the arm that sets it.
    let mut due = true;

    // Everything this desk's own devices say, which is what a subscriber is
    // carried. One copy per link, filtered against what that one asked for; see
    // `SharedState::on_heard`.
    // Where this end sends datagrams, once the caller has said it takes them.
    // Opened here rather than where the exchange is read, because opening is
    // async and a message handler is not the place for it.
    let mut sending: Option<crate::network::FastSending> = None;

    // What that socket was opened from, so that an offer which has *moved* can
    // be told from the one already being sent to.
    //
    // Without it this end opened once and never again, because the only question
    // asked was whether it had a socket at all. That was right while a port
    // could not move under a live link and is wrong now: a caller that has
    // rebound and said so would have been answered by an end still sending to
    // the port it had before, which is the failure the whole item is about,
    // wearing the other end's hat.
    let mut offered: Option<peer::Fast> = None;

    let mut heard = shared.shared().on_heard();
    let mut telling = shared.shared().on_telling();

    // **Closed when this server is**, which the router cannot do for it: an
    // upgraded socket runs in a task of its own, so a server that has stopped
    // does not take one with it. Invisible for a browser, since the page goes
    // when the server does — and the opposite of invisible for a peer, which
    // went on being told the link was up long after there was nothing at the
    // other end of it. See `web::Closing`.
    let result = loop {
        // **Everything that may wait is done here, outside the select.** One of
        // its arms carries a value that cannot cross a thread, so an `await`
        // inside any of them would make this whole socket un-spawnable — and the
        // fast path's send is an await. The clock arm sets this and the work is
        // done at the top of the next turn, which is the shape the dialling end
        // already has for its restatements.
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

            // Opened when the caller has said where to send, and opened again
            // whenever it says somewhere different. A link that was never
            // offered one stays on the control socket, which is what every link
            // does until somebody turns this on.
            //
            // Taken out from under the lock first: a guard held across an await
            // is a lock held for as long as a socket takes to open.
            let asked = *asked_fast.lock();

            if asked != offered {
                offered = asked;

                // A withdrawal is an offer too — `Fast { port: None }` is how
                // the far end says to stop — and `open` answers `None` to it,
                // so both are this one line.
                sending = match asked {
                    Some(fast) => {
                        crate::network::FastSending::open(&from.ip().to_string(), fast).await
                    }
                    None => None,
                };
            }

            // Checked on the clock rather than woken on, because it happens once
            // and immediately: the greeting is the first message a caller sends,
            // and until it lands there is nothing here to do anyway.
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
                // The fast path where there is one, and nothing is answered on
                // it: a run that could not be sent is a block that is lost,
                // which is what this mode is. **Except one too long for a
                // datagram**, which falls through to the reliable path rather
                // than being dropped.
                if let Some(sending) = sending.as_mut()
                    && sending.send(run).await
                {
                    continue;
                }

                // A socket that has gone is not reported here: `server.run()` is
                // the arm that says so, and it says it once rather than once per
                // stream.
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
            // One of this desk's ports moved, which is the only thing that
            // moves what a machine offers. Drained rather than inspected, for
            // the reason the dialling end drains it.
            () = client.notified() => {
                while client.next().is_some() {}
                restate = true;
                due = true;
            }
            // **This end's port moved, and this end cannot ask a question.**
            //
            // The dialling end pushes a move by re-asking `Datagrams`; there is
            // no asking from here, so what goes out is word that it happened and
            // the far end asks again. That keeps a token being issued in exactly
            // one place — the arm below, on the socket that has already checked
            // a key — rather than in two that could drift.
            //
            // Marked as seen before it is sent, so a move landing while this is
            // in flight is still a move that gets said.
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
            // One of this desk's devices said something, which goes to whoever
            // asked for it. Filtered here rather than at the source, because a
            // broadcast is what an advertisement *is*: one stream, and every
            // link takes what it was asked for.
            heard = heard.recv() => {
                let Ok((device, data)) = heard else {
                    // Lagged, which loses messages rather than holding the desk
                    // up — the only thing a controller's traffic may do — or the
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
                due = true;

                let now = shared.shared().graph_clock_rate();

                if now != clocked {
                    clocked = now;
                    restate = true;
                }
            }
            // **The doorbell.** A cycle says once per wakeup that it has put
            // something in, and this is a link hearing it rather than finding
            // out on a clock — which is what the clock above is now only a
            // backstop for.
            () = bell.notified() => due = true,
            // **A greeting was accepted**, and what follows one is this end
            // saying what it has. Woken rather than waited for, so the statement
            // goes in the same breath as the welcome: see `Handler::welcomed`.
            Ok(()) = welcomed_rx.changed() => due = true,
            // Only where this end has a socket of its own; see the dialling end
            // for why.
            _ = beats.tick(), if sending.is_some() && watching => beat = true,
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
    /// Which port this end takes datagrams on, which is what a `Datagrams`
    /// question is answered with. What is bound rather than what is stored; see
    /// [`crate::network::taking`].
    taking: crate::network::Offer,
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
    /// Trips when a greeting has been accepted.
    ///
    /// **Said rather than polled for.** What follows a welcome is this end
    /// restating everything it has, and that statement is what the link is built
    /// out of — so it goes at the moment there is somebody to hear it rather
    /// than on the next turn of a clock. A far end that registered its listeners
    /// a moment late would miss it, and the next one comes only when something
    /// here moves.
    welcomed: tokio::sync::watch::Sender<bool>,
    /// What this socket shares and is asked for, made when the greeting lands
    /// and shared with the loop that restates it.
    ///
    /// **One of them per socket, not one per message.** What the far end asked
    /// for has to be remembered to be honoured — nothing is carried for a device
    /// nobody asked for — and so does the run counter, which says whether
    /// anything was lost.
    sharing: Arc<parking_lot::Mutex<Option<super::sharing::Sharing>>>,
    /// Where the far end says it takes datagrams, once it has said.
    ///
    /// Held for the loop below to act on, because the exchange arrives as a
    /// message and the socket is opened where the sending is done.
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

                // The loop wakes on this and says what this desk offers, in the
                // same breath as the welcome rather than up to a send interval
                // after it.
                let _ = self.welcomed.send(true);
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

                    // Whose they are, which the greeting is the only place this
                    // end could have learned: what is published has to outlive
                    // the socket it arrived on.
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
            // **Where this machine takes datagrams, and what may feed it.** The
            // one endpoint here that is genuinely asymmetric, and it is
            // asymmetric because a question is: the end that answers a websocket
            // cannot ask one. So the caller asks, and one exchange settles both
            // directions.
            peer::Request::Datagrams => {
                // **What is bound, not what is stored.** The two differ while a
                // move is being made and for good after one that failed, and
                // answering with the row would send a caller at a port nothing
                // is listening on.
                let mine = *self.taking.borrow();

                // Issued here because this is the socket that has already
                // checked a key, and only where there is a socket to feed: a
                // token for a port nobody is listening on is an invitation to
                // send into nothing.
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

                // And what the caller offered, which is where this end sends. It
                // is opened on the caller's own address rather than on anything
                // it said about itself; see `network::fast::Sending::open`.
                if let Some(fast) = incoming.read::<peer::Fast>() {
                    *self.fast.lock() = Some(fast);
                }

                outgoing.write(answer);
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
/// decides — the same argument `audio::control::deliver_controllers` is a function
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
            datagrams: None,
            datagram_host: None,
            jitter: 0,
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
