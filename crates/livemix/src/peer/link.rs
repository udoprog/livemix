//! Going and knocking on another livemix's door, and keeping the link up.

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

        while client.next().is_some() {}

        client.notified().await;
    }
}

/// The tasks, and the row each was started from.
struct Links {
    live: HashMap<PeerId, Link>,
    engine: Arc<crate::network::Engine>,
    offered: crate::network::Offer,
}

struct Link {
    peer: Peer,
    task: JoinHandle<()>,
}

impl Links {
    /// Start what is missing, stop what is gone, and restart what has moved.
    fn reconcile(&mut self, shared: &Shared) {
        self.engine.set_jitter(shared.shared().peer_config().jitter);

        let wanted = shared
            .shared()
            .peers()
            .into_iter()
            .collect::<HashMap<_, _>>();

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
pub(super) async fn dial(
    shared: &Shared,
    engine: &Arc<crate::network::Engine>,
    id: PeerId,
    peer: &Peer,
    mut taking: crate::network::Offer,
) -> Result<()> {
    if !crate::sandbox::may_dial(&peer.address.host, peer.address.port) {
        anyhow::bail!(
            "A confined desk dials only the desks its own process serves, not {}",
            peer.address
        );
    }

    let url = format!("ws://{}/peer", peer.address);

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

    let _abort = AbortOnDrop(driver);

    loop {
        let link = crate::network::LinkId::next();

        shared.shared().set_peer_state(id, PeerState::Connecting);

        if !states.wait_until(ws::State::Open).await {
            return Ok(());
        }

        let carried = handle.on_broadcast::<peer::Carried>();
        let offered = handle.on_broadcast::<peer::Offered>();
        let advertised = handle.on_broadcast::<peer::Shared>();
        let subscribed = handle.on_broadcast::<peer::Subscribes>();
        let said = handle.on_broadcast::<peer::Said>();
        let told = handle.on_broadcast::<peer::Told>();
        let rebound = handle.on_broadcast::<peer::Rebound>();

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
            Err(error) => {
                tracing::debug!(?error, "A peer did not answer the greeting");
                shared.shared().set_peer_state(id, PeerState::Down);
                states.wait_until(ws::State::Closed).await;
                continue;
            }
        };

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
            peer::Greeting::Refused(refusal) => {
                tracing::warn!(%refusal, "A peer refused this machine");
                shared.shared().set_peer_state(id, PeerState::Refused);
                return Ok(());
            }
        };

        let fast = {
            let mine = *taking.borrow_and_update();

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

        shared.shared().set_peer_fast(id, sending.is_some());

        let mut live = Live {
            shared,
            peer: id,
            engine,
            link,
            far,
            host: peer.address.host.clone(),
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

        carry(&handle, &mut states, &mut live).await;

        live.sharing.gone(&shared.shared());

        engine.close(link);
        shared.shared().set_peer_state(id, PeerState::Down);
    }
}

/// A task that is stopped when the thing that started it goes.
struct AbortOnDrop(JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// How long a link waits before looking anyway.
pub(super) const SEND_INTERVAL: Duration = Duration::from_millis(5);

/// One conversation, for as long as the socket under it lasts.
struct Live<'a> {
    shared: &'a Shared,
    peer: PeerId,
    engine: &'a Arc<crate::network::Engine>,
    link: crate::network::LinkId,
    far: String,
    host: String,
    offering: Offering,
    sending: Option<crate::network::FastSending>,
    taking: crate::network::Offer,
    sharing: Sharing,
    carried: ws::Listener<peer::Carried>,
    offered: ws::Listener<peer::Offered>,
    advertised: ws::Listener<peer::Shared>,
    subscribed: ws::Listener<peer::Subscribes>,
    said: ws::Listener<peer::Said>,
    told: ws::Listener<peer::Told>,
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

    let mut beats = interval(crate::network::BEAT);
    beats.set_missed_tick_behavior(MissedTickBehavior::Delay);

    let mut faults = api::PeerFaults::default();

    let mut counting = interval(Duration::from_secs(1));
    counting.set_missed_tick_behavior(MissedTickBehavior::Delay);

    shared.shared().set_peer_faults(*peer, faults);

    let mut opened = tokio::time::Instant::now();

    let mut watching = taking.borrow().is_some();

    let client = shared.notify_client();

    let mut heard = shared.shared().on_heard();
    let mut telling = shared.shared().on_telling();

    let mut run = Vec::new();

    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);

    let bell = engine.bell(link);

    let mut restate = true;

    let mut clocked = shared.shared().graph_clock_rate();

    loop {
        if restate {
            restate = false;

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

        engine.outgoing(link, &mut runs);

        for run in runs.iter() {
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
            () = bell.notified() => continue,
            Ok(()) = taking.changed() => {
                let mine = *taking.borrow_and_update();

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
                    None => tracing::warn!("No longer taking datagrams; carrying over the control socket"),
                }

                opened = tokio::time::Instant::now();
                watching = mine.is_some();
                continue;
            }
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
            _ = beats.tick(), if sending.is_some() && watching => {
                let quiet = match engine.datagram_since(link) {
                    Some(since) => since > crate::network::WINDOW,
                    None => opened.elapsed() > crate::network::WINDOW,
                };

                if quiet {
                    tracing::warn!("No datagrams arrived; carrying over the control socket");
                    *sending = None;
                    shared.shared().set_peer_fast(*peer, false);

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
            packet = heard.recv() => {
                let Ok((device, data)) = packet else {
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

                *sending = match answer.decode() {
                    Ok(fast) => crate::network::FastSending::open(host, fast).await,
                    Err(_) => None,
                };

                shared.shared().set_peer_fast(*peer, sending.is_some());

                match sending.is_some() {
                    true => tracing::info!("The peer moved its port; carrying over datagrams again"),
                    false => tracing::warn!("The peer takes no datagrams; carrying over the control socket"),
                }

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
            () = client.notified() => {
                while client.next().is_some() {}
                restate = true;
                continue;
            }
            packet = carried.recv() => {
                let Some(Ok(packet)) = packet else {
                    continue;
                };

                if let Ok(frame) = packet.decode() {
                    engine.carried(link, &frame);
                }

                continue;
            }
            packet = offered.recv() => {
                let Some(Ok(packet)) = packet else {
                    continue;
                };

                if let Ok(offers) = packet.decode() {
                    engine.offered_from(&shared.shared(), link, sharing.machine(), far, &offers);
                }

                continue;
            }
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
                _ => return,
            },
        }
    }
}
