//! Going and knocking on another livemix's door, and keeping the link up.
//!
//! # One task per configured peer, and a pass that starts and stops them
//!
//! A peer is a row somebody typed, so the set of them changes while livemix
//! runs. The supervisor watches the rows and keeps exactly one task per row —
//! and it compares rather than reacting to which row moved, for the reason the
//! ears do: an event saying "this peer changed" cannot say whether the address
//! moved or only the name without reading the row anyway, and three peers added
//! in one edit should be one pass.
//!
//! A task is restarted when the row it was started from changes at all. That is
//! blunter than it needs to be — renaming a peer takes its link down and puts it
//! back — and it is the honest version of the alternative, which is a list of
//! which fields are worth reconnecting for that would be wrong the first time
//! one was added.
//!
//! # Reconnection is not this file's
//!
//! [`ws::Service`] reconnects with backoff on its own. What is here is what that
//! cannot know: whether the far end *welcomed* us, and what to tell the rest of
//! livemix about where the link stands.
//!
//! # A refusal ends the task
//!
//! [`peer::Refusal`] is permanent by construction: a version mismatch or a bad
//! key will not come right by trying again, so retrying is a machine knocking on
//! a door it has been told about, forever. The task stops, the state says
//! `Refused`, and the thing that starts it again is somebody editing the row —
//! which is exactly the person the refusal was for.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use api::{Peer, PeerId, PeerState};
use musli_web::tungstenite029::prelude::*;
use tokio::task::JoinHandle;
use tokio::time::{Duration, MissedTickBehavior, interval};
use tracing::Instrument;

use crate::{Shared, SharedClient};

use super::offering::Offering;
use super::sharing::Sharing;

/// Keep one link per configured peer, for as long as this runs.
///
/// Woken by the client queue, which is how every other pass in livemix hears
/// that a setting moved.
pub(crate) async fn supervise(
    shared: Shared,
    engine: Arc<crate::network::Engine>,
    client: SharedClient,
) -> Result<()> {
    let mut links = Links {
        live: HashMap::new(),
        engine,
    };

    loop {
        links.reconcile(&shared);

        // Drained rather than inspected: what has to be true afterwards is that
        // the tasks match the rows, and that is answered by comparing them. A
        // pass woken by something unrelated compares, finds nothing, and waits
        // again.
        while client.next().is_some() {}

        client.notified().await;
    }
}

/// The tasks, and the row each was started from.
struct Links {
    live: HashMap<PeerId, Link>,
    /// What every link carries, shared with the sockets this machine *answers*
    /// as well: one table per machine, keyed by link rather than by peer.
    engine: Arc<crate::network::Engine>,
}

struct Link {
    /// What it was started from, so a row that has moved can be told from one
    /// that has not.
    peer: Peer,
    task: JoinHandle<()>,
}

impl Links {
    /// Start what is missing, stop what is gone, and restart what has moved.
    fn reconcile(&mut self, shared: &Shared) {
        let wanted = shared
            .shared()
            .peers()
            .into_iter()
            .collect::<HashMap<_, _>>();

        // Stopped first, so a row that was edited does not hold two sockets open
        // at once — and a peer whose address moved is not still talking to the
        // machine at the old one.
        self.live.retain(|id, link| {
            if wanted.get(id) == Some(&link.peer) {
                return true;
            }

            link.task.abort();
            false
        });

        shared.shared().retain_peer_states(&wanted);

        for (id, peer) in wanted {
            if self.live.contains_key(&id) {
                continue;
            }

            let task = tokio::spawn({
                let shared = shared.clone();
                let engine = self.engine.clone();
                let peer = peer.clone();
                let span = tracing::info_span!("peer", %id);

                async move {
                    if let Err(error) = dial(&shared, &engine, id, &peer).await {
                        tracing::warn!(?error, "Link failed");
                        shared.shared().set_peer_state(id, PeerState::Down);
                    }
                }
                .instrument(span)
            });

            self.live.insert(id, Link { peer, task });
        }
    }
}

/// Hold one link up, from the first knock until the row it was made from goes.
///
/// Returns only on a refusal or on the service going away; everything else is a
/// reconnection, which [`ws::Service`] does under this loop.
async fn dial(
    shared: &Shared,
    engine: &Arc<crate::network::Engine>,
    id: PeerId,
    peer: &Peer,
) -> Result<()> {
    // Plain `ws` and no TLS, which is what the credential's own documentation
    // says this is: a box on a stage has no hostname and nothing to get a
    // certificate for. See `api::PeerConfig`.
    let url = format!("ws://{}/peer", peer.address);

    // **Where a failure is noticed**, and it has to be here rather than in the
    // loop below: the service reconnects on its own, so a loop waiting for the
    // socket to open waits through every failed attempt without ever being told
    // one happened. A desk pointed at a machine that is not switched on yet
    // would have sat on `Connecting` forever, which is the one state that says
    // "wait a moment" — and it would have been saying it for the rest of the
    // night.
    //
    // At debug in the log, because that same case fails on a clock and must not
    // fill it; the *state* is what says so, which is what a person reads.
    let on_error = {
        let shared = shared.clone();

        move |error| {
            tracing::debug!(?error, "Peer socket error");
            shared.shared().set_peer_state(id, PeerState::Down);
        }
    };

    let mut service = ws::connect(&url).on_error(on_error).build();

    let handle = service.handle().clone();
    let mut states = handle.on_state_change();

    let driver = tokio::spawn(async move {
        if let Err(error) = service.run().await {
            tracing::debug!(?error, "Peer service stopped");
        }
    });

    // Dropped on the way out however this returns, so a task that is aborted
    // does not leave a socket reconnecting behind it.
    let _abort = AbortOnDrop(driver);

    loop {
        // A new conversation each time round, which is what a link coming back
        // is: whatever a stream meant on the socket that dropped, it does not
        // mean it now. See `network::LinkId`.
        let link = crate::network::LinkId::next();

        shared.shared().set_peer_state(id, PeerState::Connecting);

        if !states.wait_until(ws::State::Open).await {
            // The service is gone, which happens only when this task is being
            // taken down: the row has changed or livemix is stopping.
            return Ok(());
        }

        // What this machine calls itself, so the far end's list can show it. Its
        // *own* name rather than what the peer calls this desk, which is the
        // peer's business and is stored over there.
        let mine = shared.shared().peer_config();
        let name = mine.name.unwrap_or_else(super::hostname);

        let greeting = handle
            .request()
            .body(peer::Hello {
                version: peer::VERSION,
                key: &peer.key,
                name: &name,
                machine: mine.machine.map(super::machine),
            })
            .send()
            .await;

        let packet = match greeting {
            Ok(packet) => packet,
            // The socket went between opening and answering, which is a
            // reconnection rather than a refusal: back to the top, where the
            // service is already trying again.
            Err(error) => {
                tracing::debug!(?error, "A peer did not answer the greeting");
                shared.shared().set_peer_state(id, PeerState::Down);
                states.wait_until(ws::State::Closed).await;
                continue;
            }
        };

        // What the far end calls itself, which is what its box in the patchbay
        // is drawn as. Its own name rather than the one stored in the row here:
        // the row is what *this* desk calls it, and a machine that has been
        // renamed should say so without anybody editing two places.
        let (far, machine) = match packet.decode()? {
            peer::Greeting::Welcome {
                version,
                name,
                machine,
            } => {
                tracing::info!(%version, name, "Joined a peer");
                shared.shared().set_peer_state(id, PeerState::Connected);
                (name.to_owned(), machine.map(super::machine_of))
            }
            // Permanent, and the task ends here. What starts it again is
            // somebody editing the row, which is the person a refusal is for.
            peer::Greeting::Refused(refusal) => {
                tracing::warn!(%refusal, "A peer refused this machine");
                shared.shared().set_peer_state(id, PeerState::Refused);
                return Ok(());
            }
        };

        // **What the far end sends, which arrives the other way round.** A
        // request travels dialling→answering and a broadcast travels back, and
        // that difference is a fact about websockets rather than about links —
        // both ends hand the engine the same frame, and nothing under this point
        // can tell which of the two it came from. See `peer::Carried`.
        //
        // Registered per connection rather than once, because `link` is what a
        // stream is keyed by and a reconnection is a new one: a listener kept
        // across the gap would file the new socket's runs under the old
        // conversation.
        let mut live = Live {
            shared,
            engine,
            link,
            far,
            // What this end has to offer, which is this desk's own MIDI ports.
            offering: Offering::new(link),
            sharing: Sharing::new(machine),
            carried: handle.on_broadcast::<peer::Carried>(),
            // And what the far end offers, which arrives the other way round for
            // the reason a run does.
            offered: handle.on_broadcast::<peer::Offered>(),
            advertised: handle.on_broadcast::<peer::Shared>(),
            subscribed: handle.on_broadcast::<peer::Subscribes>(),
            said: handle.on_broadcast::<peer::Said>(),
            told: handle.on_broadcast::<peer::Told>(),
        };

        // Up, and carrying. Everything below this is signal; the link is done
        // deciding anything.
        carry(&handle, &mut states, &mut live).await;

        // What the far end was sharing goes with the link, which is what makes
        // it live: what survives is the subscription over here.
        live.sharing.gone(&shared.shared());

        engine.close(link);
        shared.shared().set_peer_state(id, PeerState::Down);
    }
}

/// A task that is stopped when the thing that started it goes.
///
/// The service outlives nothing: a link whose row was edited is a link whose
/// socket must not still be reconnecting when its replacement dials.
struct AbortOnDrop(JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// How often a link looks for something to send.
///
/// **A clock, and it should not be one.** What produces signal is a cycle, which
/// knows exactly when it has something — so the right shape is a doorbell, and
/// livemix already has the one it would be (`Wake`, which is how the audio
/// thread wakes the main loop). It is a clock here because nothing feeds a
/// stream from the audio thread yet: the item that puts a port on one is where
/// the doorbell belongs, and a poll that is wrong by two milliseconds until then
/// is honest about being temporary in a way that a wrong doorbell would not be.
///
/// Two milliseconds rather than a quantum: what is carried is coalesced anyway,
/// so a busy link sends bigger runs rather than more of them.
pub(super) const SEND_INTERVAL: Duration = Duration::from_millis(2);

/// One conversation, for as long as the socket under it lasts.
///
/// **Everything here is per connection**, which is the whole reason it is a
/// struct: a stream is keyed by link and a reconnection is a new link, so a
/// listener or a numbering kept across the gap would file the new socket's runs
/// under the old conversation.
struct Live<'a> {
    shared: &'a Shared,
    engine: &'a Arc<crate::network::Engine>,
    link: crate::network::LinkId,
    /// What the far end calls itself, which is what its box in the patchbay is
    /// drawn as.
    far: String,
    offering: Offering,
    /// What this end shares and what it wants of what the far end shares, keyed
    /// by the machine the greeting named.
    sharing: Sharing,
    carried: ws::Listener<peer::Carried>,
    offered: ws::Listener<peer::Offered>,
    advertised: ws::Listener<peer::Shared>,
    subscribed: ws::Listener<peer::Subscribes>,
    said: ws::Listener<peer::Said>,
    told: ws::Listener<peer::Told>,
}

/// Carry what the engine has for this link, until the link goes.
async fn carry(handle: &ws::Handle, states: &mut ws::StateListener, live: &mut Live<'_>) {
    let Live {
        shared,
        engine,
        link,
        far,
        offering,
        sharing,
        carried,
        offered,
        advertised,
        subscribed,
        said,
        told,
    } = live;

    let link = *link;
    let mut runs = Vec::new();
    let mut ticks = interval(SEND_INTERVAL);

    // What moves an offer is one of this desk's ports moving, and this is how
    // that is heard. Its own subscriber rather than the supervisor's, because
    // what each link has to restate is its own numbering.
    let client = shared.notify_client();

    // Everything this desk's own devices say, and everything it is telling
    // devices on other machines. One copy per link, filtered against what this
    // one asked for and what it holds; see `SharedState::on_heard`.
    let mut heard = shared.shared().on_heard();
    let mut telling = shared.shared().on_telling();

    // Where one device's message is framed as a run of one, reused so that a
    // busy surface does not cost an allocation per press.
    let mut run = Vec::new();

    // A tick missed while a send was in flight is not a tick to make up: what
    // did not go then is still waiting and goes now, in one bigger run.
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);

    // Said once as soon as the link is up, because an offer is a statement and
    // the far end has nothing to draw until it has been made.
    let mut restate = true;

    loop {
        if restate {
            restate = false;

            // Answered with nothing and not waited on for anything but the
            // socket: each of these is a statement rather than a question, and
            // what is offered is already leaving. See `peer::Offering`.
            let offers = offering
                .restate(&shared.shared(), engine)
                .map(super::offering::wire);

            if let Some(offers) = offers
                && handle.request().body(offers).send().await.is_err()
            {
                return;
            }

            let devices = sharing
                .restate_shared(&shared.shared())
                .map(super::sharing::shared_wire);

            if let Some(devices) = devices
                && handle.request().body(devices).send().await.is_err()
            {
                return;
            }

            let wanted = sharing
                .restate_wanted(&shared.shared())
                .map(super::sharing::wanted_wire);

            if let Some(wanted) = wanted
                && handle.request().body(wanted).send().await.is_err()
            {
                return;
            }
        }

        tokio::select! {
            _ = ticks.tick() => {}
            // One of this desk's devices said something, which goes to whoever
            // asked for it — and something this desk is telling a device on the
            // far end, which goes only where it holds the claim. Both the same
            // way round as the answering end sends them; see `peer::Saying`.
            packet = heard.recv() => {
                let Ok((device, data)) = packet else {
                    // Lagged, which loses messages rather than holding the desk
                    // up, or the sender is gone, which is livemix stopping.
                    continue;
                };

                let Some(seq) = sharing.says(device) else {
                    continue;
                };

                super::sharing::frame(&mut run, &data);

                let sent = handle
                    .request()
                    .body(peer::Says {
                        device: peer::DeviceId::new(device.get()),
                        seq,
                        messages: &run[..],
                    })
                    .send()
                    .await;

                if sent.is_err() {
                    return;
                }

                continue;
            }
            packet = telling.recv() => {
                let Ok((device, data)) = packet else {
                    continue;
                };

                let Some((remote, seq)) = sharing.tells(&shared.shared(), device) else {
                    continue;
                };

                super::sharing::frame(&mut run, &data);

                let sent = handle
                    .request()
                    .body(peer::Tells {
                        device: peer::DeviceId::new(remote.get()),
                        seq,
                        messages: &run[..],
                    })
                    .send()
                    .await;

                if sent.is_err() {
                    return;
                }

                continue;
            }
            // What a device the far end shares just said, and what a machine
            // driving one of this desk's is telling it.
            packet = said.recv() => {
                let Some(Ok(packet)) = packet else {
                    continue;
                };

                if let Ok(says) = packet.decode() {
                    super::sharing::said(&shared.shared(), sharing, &says);
                }

                continue;
            }
            packet = told.recv() => {
                let Some(Ok(packet)) = packet else {
                    continue;
                };

                if let Ok(tells) = packet.decode() {
                    super::sharing::told(&shared.shared(), sharing, &tells);
                }

                continue;
            }
            // One of this desk's ports moved, or one of its devices, or what
            // this desk wants of the far end's. Drained rather than inspected:
            // what has to be true afterwards is that what was said matches what
            // is stored, and that is answered by comparing them — a pass woken
            // by something unrelated compares, finds nothing changed, and says
            // nothing.
            () = client.notified() => {
                while client.next().is_some() {}
                restate = true;
                continue;
            }
            // **What the far end sends, which arrives the other way round.** A
            // run travels dialling→answering as a request and back as a
            // broadcast, and that difference is a fact about websockets rather
            // than about links: both ends hand the engine the same frame, and
            // nothing under this point can tell which of the two it came from.
            // See `peer::Carried`.
            packet = carried.recv() => {
                let Some(Ok(packet)) = packet else {
                    // The service is gone, or the socket errored; the state
                    // listener above is what says which.
                    continue;
                };

                // A frame this build cannot read is dropped rather than ending
                // the link, for the reason the answering end drops one: a run
                // that could not be decoded must not become a link that stops
                // carrying.
                if let Ok(frame) = packet.decode() {
                    engine.carried(link, &frame);
                }

                continue;
            }
            // What the far end is sending, restated whole. Handed to the
            // engine exactly as the answering end hands it: what a machine
            // offers is the same statement whichever shape it arrived in.
            packet = offered.recv() => {
                let Some(Ok(packet)) = packet else {
                    continue;
                };

                if let Ok(offers) = packet.decode() {
                    engine.offered_from(&shared.shared(), link, far, &offers);
                }

                continue;
            }
            // What the far end shares, and what it wants of what this end
            // shares. Both restated whole and both handled exactly as the
            // answering end handles them; see `peer::sharing`.
            packet = advertised.recv() => {
                let Some(Ok(packet)) = packet else {
                    continue;
                };

                if let Ok(devices) = packet.decode() {
                    sharing.heard(&shared.shared(), &devices);
                }

                continue;
            }
            packet = subscribed.recv() => {
                let Some(Ok(packet)) = packet else {
                    continue;
                };

                if let Ok(wanted) = packet.decode() {
                    sharing.asked(&shared.shared(), &wanted);
                }

                continue;
            }
            open = states.changed() => match open {
                Some(state) if state.is_open() => continue,
                // Closed, or the service is gone. Either way this link is over
                // and the loop above it decides what happens next.
                _ => return,
            },
        }

        engine.outgoing(link, &mut runs);

        for run in runs.drain(..) {
            let sent = handle
                .request()
                .body(peer::Frame {
                    stream: run.stream,
                    mine: run.mine,
                    seq: run.seq,
                    messages: &run.messages[..],
                })
                .send()
                .await;

            // The socket went. Not reported here: the state listener above is
            // what says so, and it says it once rather than once per stream.
            if sent.is_err() {
                return;
            }
        }
    }
}
