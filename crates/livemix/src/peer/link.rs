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
    offered: crate::network::Offer,
) -> Result<()> {
    let mut links = Links {
        live: HashMap::new(),
        engine,
        offered,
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
    /// Which port to offer a far end, and where a link hears that it has moved.
    ///
    /// Handed to each link rather than read from the stored row, because the row
    /// says what somebody *asked* for and this says what is actually bound. A
    /// link that offered the row would send a far end at a port nothing is
    /// listening on every time a bind failed. See [`crate::network::taking`].
    offered: crate::network::Offer,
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
        // **Handed to the engine rather than read by it**, because it is asked
        // once per arriving run: reading a stored row on that path would be a
        // lock and a decode per message. Set on every pass, which is what this
        // pass is for — it compares rather than reacting to which row moved.
        self.engine.set_jitter(shared.shared().peer_config().jitter);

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
                let offered = self.offered.clone();
                let span = tracing::info_span!("peer", %id);

                async move {
                    if let Err(error) = dial(&shared, &engine, id, &peer, offered).await {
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
pub(super) async fn dial(
    shared: &Shared,
    engine: &Arc<crate::network::Engine>,
    id: PeerId,
    peer: &Peer,
    mut taking: crate::network::Offer,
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

        // **Before the greeting, and that is not a detail.** A broadcast reaches
        // nobody who is not already listening, and the far end restates
        // everything it has the moment it has welcomed this one — so a listener
        // registered after the greeting misses the first statement of what the
        // far end offers and shares, and the next one only comes when something
        // over there moves. Which may be never.
        //
        // Registered per connection rather than once, because `link` is what a
        // stream is keyed by and a reconnection is a new one: a listener kept
        // across the gap would file the new socket's runs under the old
        // conversation.
        let carried = handle.on_broadcast::<peer::Carried>();
        let offered = handle.on_broadcast::<peer::Offered>();
        let advertised = handle.on_broadcast::<peer::Shared>();
        let subscribed = handle.on_broadcast::<peer::Subscribes>();
        let said = handle.on_broadcast::<peer::Said>();
        let told = handle.on_broadcast::<peer::Told>();
        let rebound = handle.on_broadcast::<peer::Rebound>();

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
        // **Where each end takes datagrams, settled in one exchange.** Asked
        // here rather than in the loop because it is a question, and the end
        // that answers a websocket cannot ask one — so this end asks, and the
        // answer settles both directions. See `peer::Datagrams`.
        //
        // A link whose far end takes none, or whose ask went nowhere, simply
        // carries on over the control socket: this mode is an optimisation and a
        // link that could not have it is not a link that failed.
        let fast = {
            // **What is bound, not what is stored.** The two differ for as long
            // as a move is being made and for good after one that failed, and
            // offering the row would send a far end at a port nothing is
            // listening on. Marked as seen here so that only a move made *after*
            // this exchange wakes the loop below.
            let mine = *taking.borrow_and_update();

            let asked = handle
                .request()
                .body(peer::Fast {
                    port: mine,
                    token: match mine {
                        Some(_) => engine.authorise(link),
                        // Nothing to feed, so nothing to authorise: a token for
                        // a port nobody is listening on is an invitation to send
                        // into nothing.
                        None => 0,
                    },
                })
                .send()
                .await;

            match asked {
                Ok(packet) => packet.decode().ok(),
                Err(error) => {
                    tracing::debug!(?error, "A peer did not answer about datagrams");
                    None
                }
            }
        };

        let sending = match fast {
            Some(fast) => crate::network::FastSending::open(&peer.address.host, fast).await,
            None => None,
        };

        if sending.is_some() {
            tracing::info!("Carrying to this peer over datagrams");
        }

        // Said on the face of the peer, because the failure this reports is
        // otherwise silent: a link that gave up on the fast path goes on working
        // and nothing else would ever mention it.
        shared.shared().set_peer_fast(id, sending.is_some());

        let mut live = Live {
            shared,
            peer: id,
            engine,
            link,
            far,
            host: peer.address.host.clone(),
            // What this end has to offer, which is this desk's own MIDI ports.
            offering: Offering::new(link),
            sending,
            taking: taking.clone(),
            sharing: Sharing::new(machine),
            carried,
            offered,
            advertised,
            subscribed,
            said,
            told,
            rebound,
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

/// How long a link waits before looking anyway.
///
/// **A backstop, not the thing that makes it prompt.** What makes it prompt is
/// the doorbell — a cycle knows exactly when it has put something in, and
/// `Engine::ring` says so once per wakeup. This is what catches a ring that
/// landed while nobody was listening, which is possible by construction and
/// costs one turn of this rather than a link that stops sending.
///
/// It used to be the only mechanism, at two milliseconds, and that is what a run
/// waited: the fast path measured exactly as slow as the reliable one, because a
/// poll on top of a datagram is what a desk is waiting on either way. Longer now
/// than it was, because being late is no longer how this path works.
pub(super) const SEND_INTERVAL: Duration = Duration::from_millis(5);

/// One conversation, for as long as the socket under it lasts.
///
/// **Everything here is per connection**, which is the whole reason it is a
/// struct: a stream is keyed by link and a reconnection is a new link, so a
/// listener or a numbering kept across the gap would file the new socket's runs
/// under the old conversation.
struct Live<'a> {
    shared: &'a Shared,
    /// Which configured peer this link is for, so that what it is doing can be
    /// said on the face of it.
    peer: PeerId,
    engine: &'a Arc<crate::network::Engine>,
    link: crate::network::LinkId,
    /// What the far end calls itself, which is what its box in the patchbay is
    /// drawn as.
    far: String,
    /// Where this link dialled, which is where its datagrams are sent.
    ///
    /// The address this end was configured with rather than anything the far end
    /// says about itself, for the reason [`crate::network::FastSending::open`]
    /// gives: an address a machine states about *itself* is the one thing on a
    /// network most likely to be wrong. Kept because the sender has to be opened
    /// again when the far end moves, and by then the row is out of reach.
    host: String,
    offering: Offering,
    /// Where this link's datagrams go, or `None` for one carrying over the
    /// control socket; see `network::fast`.
    sending: Option<crate::network::FastSending>,
    /// Which port this end is taking datagrams on, and where it hears that the
    /// answer has changed.
    ///
    /// A link offers this to its far end and offers it again whenever it moves,
    /// which is what makes the setting one that comes into force now rather than
    /// at the next start. See [`crate::network::taking`].
    taking: crate::network::Offer,
    /// What this end shares and what it wants of what the far end shares, keyed
    /// by the machine the greeting named.
    sharing: Sharing,
    carried: ws::Listener<peer::Carried>,
    offered: ws::Listener<peer::Offered>,
    advertised: ws::Listener<peer::Shared>,
    subscribed: ws::Listener<peer::Subscribes>,
    said: ws::Listener<peer::Said>,
    told: ws::Listener<peer::Told>,
    /// Word that the far end moved where *it* takes datagrams.
    ///
    /// The mirror of [`Live::taking`], which is this end's own move. Two
    /// mechanisms for one thing because a websocket's ends are not the same
    /// shape: this end pushes by asking again, and the far end cannot ask, so it
    /// says that it moved and this end asks for it. See [`peer::Rebound`].
    rebound: ws::Listener<peer::Rebound>,
}

/// Carry what the engine has for this link, until the link goes.
async fn carry(handle: &ws::Handle, states: &mut ws::StateListener, live: &mut Live<'_>) {
    let Live {
        shared,
        peer,
        engine,
        link,
        far,
        host,
        offering,
        sending,
        taking,
        sharing,
        carried,
        offered,
        advertised,
        subscribed,
        said,
        told,
        rebound,
    } = live;

    let link = *link;
    let mut runs = crate::network::Runs::default();
    let mut ticks = interval(SEND_INTERVAL);

    // The fast path's own clock: what says nothing out loud, and what notices
    // that nothing has been said back. Its own rather than the send clock's,
    // because one is per run and this is per second.
    let mut beats = interval(crate::network::BEAT);
    beats.set_missed_tick_behavior(MissedTickBehavior::Delay);

    // What this conversation has failed to carry, since it began.
    //
    // Kept here rather than in the engine because *here* is the only thing that
    // knows when a conversation began: the engine's counters are per stream and
    // streams come and go under a link that never dropped, so a total taken
    // from them would fall every time a port was withdrawn.
    let mut faults = api::PeerFaults::default();

    // Read on a clock of its own, and a slow one. This is a number somebody
    // reads off a settings page, and the send clock ticks two hundred times a
    // second: asking that often would be a lock and a walk per tick to tell a
    // browser, once a second, something it already knew.
    let mut counting = interval(Duration::from_secs(1));
    counting.set_missed_tick_behavior(MissedTickBehavior::Delay);

    // Said once, so that a link which comes back after a bad night starts from
    // nothing rather than from what the last conversation lost. See
    // `SharedState::set_peer_faults`.
    shared.shared().set_peer_faults(*peer, faults);

    // When this link started expecting datagrams, so that "none yet" and "none
    // for a while" are told apart: a link that has never had one is one whose
    // window has not started, and reading the two as one would make every link
    // fall back the instant it came up.
    //
    // Moved forward when the port moves: a fresh offer deserves a fresh window,
    // measured from when the far end was told rather than from whenever this
    // link happened to open.
    let mut opened = tokio::time::Instant::now();

    // Whether this end takes datagrams at all, which is whether there is
    // anything for the watch below to be watching for.
    //
    // Read off what is bound rather than off the stored row, for the reason the
    // offer above is: a machine whose bind failed has a port written down and no
    // socket, and a window waiting on datagrams that can never arrive would
    // expire every time and take a working path down with it.
    let mut watching = taking.borrow().is_some();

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

    // This link's own bell, which holds a permit until this loop comes back to
    // it — so a ring that lands while a run is being sent is heard rather than
    // missed. See `Engine::ring`.
    let bell = engine.bell(link);

    // Said once as soon as the link is up, because an offer is a statement and
    // the far end has nothing to draw until it has been made.
    let mut restate = true;

    // What this desk was last clocked at.
    //
    // **Compared rather than waited for**, because nothing announces a clock:
    // `web::serve` polls and compares it once a second for the same reason, and
    // a reading that is a moment late has lost nothing. A *link* is not a
    // reading — what a stale clock costs here is audio offered at a rate this
    // desk is no longer running, or never offered at all, which is the ordinary
    // case on a machine whose backend connects a moment after its links come up.
    //
    // Two atomic loads, on a clock this loop already wakes on.
    let mut clocked = shared.shared().graph_clock_rate();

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

        // **Sent before waiting, rather than after.** A doorbell is only worth
        // having if hearing it leads straight to a send: with the wait first,
        // being woken meant going round to wait again, which is the clock this
        // was meant to replace wearing a different hat.
        engine.outgoing(link, &mut runs);

        for run in runs.iter() {
            // The fast path where there is one, and nothing is answered on it: a
            // run that could not be sent is a block that is lost, which is what
            // this mode is. **Except one too long for a datagram**, which falls
            // through to the reliable path rather than being dropped — see
            // `network::fast::Sending::send`.
            if let Some(sending) = sending.as_mut()
                && sending.send(run).await
            {
                continue;
            }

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

        tokio::select! {
            _ = ticks.tick() => {
                let now = shared.shared().graph_clock_rate();

                if now != clocked {
                    clocked = now;
                    restate = true;
                }
            }
            // **The doorbell**, which is what makes a run prompt: a cycle says
            // once per wakeup that it has put something in, and this is a link
            // hearing it rather than finding out on a clock.
            () = bell.notified() => continue,
            // **This end's port moved**, so the far end is told where to send
            // now. Over the socket that is already up: nothing about the link
            // itself has changed, and re-dialling it to move a UDP port would
            // take the control socket down to fix the fast one.
            //
            // The same message the give-up path sends to withdraw, which is what
            // makes this one exchange rather than a mode of its own — it settles
            // both directions, so a port coming back is a path coming back.
            Ok(()) = taking.changed() => {
                let mine = *taking.borrow_and_update();

                // A token per offer rather than one reused. The far end is being
                // told to feed a socket it was not feeding a moment ago, and the
                // old token belongs to the conversation that is ending.
                let told = handle
                    .request()
                    .body(peer::Fast {
                        port: mine,
                        token: match mine {
                            Some(_) => engine.authorise(link),
                            None => 0,
                        },
                    })
                    .send()
                    .await;

                if told.is_err() {
                    return;
                }

                match mine {
                    Some(port) => tracing::info!(port, "Taking datagrams on a new port; told the peer"),
                    // Nothing to take them on. Said rather than silent, because a
                    // link quietly leaving the fast path is the failure this mode
                    // is most likely to produce.
                    None => tracing::warn!("No longer taking datagrams; carrying over the control socket"),
                }

                // **Where the window starts again.** A link that had given up on
                // this path has `watching` false and would otherwise never look
                // again; a move is a fresh offer and deserves a fresh window,
                // measured from now rather than from whenever this link opened.
                opened = tokio::time::Instant::now();
                watching = mine.is_some();
                continue;
            }
            // What this link has failed to carry, drained from the streams that
            // counted it and added to this conversation's running total.
            //
            // **Drained even where nothing is drawn**, because leaving it in the
            // engine would mean a stream that is withdrawn takes its losses with
            // it, and the count would fall for a reason nobody could work out.
            _ = counting.tick() => {
                let since = engine.faults(link);

                if since.any() {
                    faults.lost = faults.lost.saturating_add(since.lost);
                    faults.late = faults.late.saturating_add(since.late);
                    faults.dropped = faults.dropped.saturating_add(since.dropped);

                    shared.shared().set_peer_faults(*peer, faults);
                }

                continue;
            }
            // **Nothing on the fast path is ever answered**, so this is the only
            // thing that says it works: a heartbeat out, and a look at whether
            // anything has come back. See `network::fast`.
            // **Only where this end has a socket of its own.** The watch is for
            // datagrams *arriving*, and an end that takes none can never see one
            // — so a window waiting on that would expire every time and take a
            // path that works down with it. The fast path is switched on where
            // datagrams are received, so one end taking them and the other not
            // is an ordinary way for a firewall to be opened.
            _ = beats.tick(), if sending.is_some() && watching => {
                let quiet = match engine.datagram_since(link) {
                    Some(since) => since > crate::network::WINDOW,
                    None => opened.elapsed() > crate::network::WINDOW,
                };

                if quiet {
                    // **Said, not silent.** A link quietly not receiving
                    // anything is the failure this whole mode is most likely to
                    // produce, and the one a person would spend an evening on.
                    tracing::warn!("No datagrams arrived; carrying over the control socket");
                    *sending = None;
                    shared.shared().set_peer_fast(*peer, false);

                    // And the far end is told to stop sending them, by taking
                    // back the port this end offered. One exchange settles both
                    // directions, which is what makes withdrawing one message
                    // rather than two.
                    let asked = handle
                        .request()
                        .body(peer::Fast { port: None, token: 0 })
                        .send()
                        .await;

                    if asked.is_err() {
                        return;
                    }

                    continue;
                }

                if let Some(sending) = sending.as_mut() {
                    sending.beat().await;
                }

                continue;
            }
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
            // **The far end moved where it takes datagrams**, and it cannot ask
            // a question to say where to. So it says only that it moved, and the
            // question is asked from this end, which is the end that can.
            //
            // The same question as at setup, deliberately: it settles both
            // directions, so this restates this end's port in the same breath as
            // it learns the far end's. Nothing else is a special case.
            packet = rebound.recv() => {
                let Some(Ok(_)) = packet else {
                    continue;
                };

                let mine = *taking.borrow();

                let asked = handle
                    .request()
                    .body(peer::Fast {
                        port: mine,
                        token: match mine {
                            Some(_) => engine.authorise(link),
                            None => 0,
                        },
                    })
                    .send()
                    .await;

                let Ok(answer) = asked else {
                    return;
                };

                // Opened again on the far end's new answer, or let go where it
                // now takes none. A withdrawal reads the same way here as it
                // does anywhere else: `open` answers `None` to a port of `None`.
                *sending = match answer.decode() {
                    Ok(fast) => crate::network::FastSending::open(host, fast).await,
                    Err(_) => None,
                };

                shared.shared().set_peer_fast(*peer, sending.is_some());

                match sending.is_some() {
                    true => tracing::info!("The peer moved its port; carrying over datagrams again"),
                    false => tracing::warn!("The peer takes no datagrams; carrying over the control socket"),
                }

                // A fresh offer deserves a fresh window, for the reason this
                // end's own move restarts one.
                opened = tokio::time::Instant::now();
                watching = mine.is_some();
                continue;
            }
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
                    engine.offered_from(&shared.shared(), link, sharing.machine(), far, &offers);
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
    }
}
