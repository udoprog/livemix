//! What this machine is taking datagrams on, kept in step with the setting.
//!
//! A task rather than a line in `set_config`, since binding a socket does IO and
//! the place a setting is written is under `inner.config`, which nothing here
//! holds across an await. So the write side announces and this reconciles.
//!
//! Reconciled rather than reacted to: a pass compares what is stored against what
//! is bound, the shape [`crate::peer::link::supervise`] uses. That makes a missed
//! wake survivable, which matters more here than for links — a socket that
//! reconciles late is a machine taking signal on a port its settings page says it
//! has moved off.
//!
//! Make before break: the replacement is bound and reading before the old one is
//! let go, both taking datagrams for [`HANDOVER`] in between, since signal goes
//! over datagrams instead of the control socket and a lost one is a gap somebody
//! hears. The overlap is safe because a datagram is admitted by a token the
//! [`Engine`] issues, which knows nothing about which socket carried it.
//!
//! A move that cannot be made stops the mode rather than staying on the old
//! socket: signal falls back to the control socket, so nothing is lost but the
//! optimisation.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::{Shared, SharedClient};

use super::Engine;

/// How long the socket being replaced goes on reading after its replacement is
/// up.
const HANDOVER: Duration = super::WINDOW.saturating_add(super::BEAT);

/// The port every link offers its far end, or `None` for a machine taking none.
pub(crate) type Offer = watch::Receiver<Option<u16>>;

/// What is bound now, and the task reading it.
struct Bound {
    host: Option<String>,
    port: u16,
    task: JoinHandle<()>,
}

/// Take datagrams on whatever the settings say, for as long as this runs.
pub(crate) async fn take(
    shared: Shared,
    engine: Arc<Engine>,
    client: SharedClient,
    offer: watch::Sender<Option<u16>>,
) -> Result<()> {
    let mut bound = None;

    loop {
        reconcile(&shared, &engine, &offer, &mut bound).await;

        // Drained rather than inspected, for the reason links are: what has to
        // be true afterwards is that the socket matches the row, and that is
        // answered by comparing them.
        while client.next().is_some() {}

        client.notified().await;
    }
}

/// Make what is bound match what is stored.
async fn reconcile(
    shared: &Shared,
    engine: &Arc<Engine>,
    offer: &watch::Sender<Option<u16>>,
    bound: &mut Option<Bound>,
) {
    let config = shared.shared().peer_config();
    let host = config.datagram_host;
    let wanted = config.datagrams;

    // Already serving exactly this.
    //
    // The setting is compared against what was *asked for* rather than against
    // what the socket reports, so that a machine which resolved `localhost` to
    // one of several addresses is not rebound on every pass. But a remembered
    // request is only evidence that a socket was once opened, so the reader is
    // asked whether it is still there: a task that has ended took the socket
    // with it, and a pass that trusted its own note would leave this machine
    // taking nothing while every page said otherwise. That is the failure this
    // whole item exists to remove, so it is not one to reintroduce here.
    let settled = match (bound.as_ref(), wanted) {
        (Some(bound), Some(port)) => {
            bound.port == port && bound.host == host && !bound.task.is_finished()
        }
        (None, None) => true,
        _ => false,
    };

    if settled {
        return;
    }

    let Some(port) = wanted else {
        // Switched off, and off means off now: there is no news to wait to
        // reach anybody, because what a link is being told is to stop.
        retire(bound.take(), Duration::ZERO);
        announce(offer, None);
        return;
    };

    // **Overlap only where the port is moving.** Two sockets cannot hold one
    // port, and a wildcard address conflicts with a specific one on it just as
    // surely as two specifics do: binding `0.0.0.0:8141` while `127.0.0.1:8141`
    // is still up fails with `AddrInUse`. Make-before-break across a host-only
    // change is therefore not merely wasteful, it cannot succeed — and since it
    // fails closed, the ordinary act of going back to every interface after
    // pinning one would have stopped datagrams altogether.
    //
    // Nothing is lost by letting go first here. What a far end aims at is a
    // *port*, not an address: it sends to the host it dialled, so a host-only
    // move changes nothing it is doing and there is no news in flight to wait
    // for. The gap is one bind long.
    if bound.as_ref().is_some_and(|bound| bound.port == port) {
        // **Waited for, not merely asked.** `abort` schedules a cancellation;
        // the socket is not let go until the task actually stops, and binding
        // into that gap is the very race this branch exists to avoid. Awaiting
        // the handle costs one scheduler turn and makes the hand-off ordered.
        if let Some(old) = bound.take() {
            old.task.abort();
            let _ = old.task.await;
        }
    }

    let Some(socket) = super::bind(host.as_deref(), Some(port)).await else {
        // Said by `bind` already, which knows which of the two ways it failed.
        retire(bound.take(), Duration::ZERO);
        announce(offer, None);
        return;
    };

    let task = tokio::spawn({
        let engine = engine.clone();

        async move {
            if let Err(error) = super::receive(socket, engine).await {
                tracing::warn!(?error, "Taking datagrams stopped");
            }
        }
    });

    // The new one is reading before the old one is let go, and the news goes out
    // between the two: a link told to move finds the port it is being sent to
    // already answering.
    let old = bound.replace(Bound { host, port, task });

    announce(offer, Some(port));
    retire(old, HANDOVER);
}

/// Tell every link what to offer, if it is not what they are offering already.
fn announce(offer: &watch::Sender<Option<u16>>, port: Option<u16>) {
    // Send failures are not a fault here: nobody subscribed is a machine with no
    // links, which is an ordinary way to run a mixer.
    let _ = offer.send_if_modified(|current| {
        if *current == port {
            return false;
        }

        *current = port;
        true
    });
}

/// Let a socket go, after giving whatever is still arriving on it time to.
fn retire(old: Option<Bound>, grace: Duration) {
    let Some(old) = old else {
        return;
    };

    if grace.is_zero() {
        old.task.abort();
        return;
    }

    tokio::spawn(async move {
        tokio::time::sleep(grace).await;
        old.task.abort();
    });
}
