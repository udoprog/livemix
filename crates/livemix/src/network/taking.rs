//! What this machine is taking datagrams on, kept in step with the setting.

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

/// Take datagrams on whatever the settings say, for as long as this runs -- in
/// a confined process on a port the system picks rather than the one stored,
/// and that is the port offered to links; see [`crate::sandbox`].
pub(crate) async fn take(
    shared: Shared,
    engine: Arc<Engine>,
    client: SharedClient,
    offer: watch::Sender<Option<u16>>,
) -> Result<()> {
    let mut bound = None;

    loop {
        reconcile(&shared, &engine, &offer, &mut bound).await;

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
        retire(bound.take(), Duration::ZERO);
        announce(offer, None);
        return;
    };

    if bound.as_ref().is_some_and(|bound| bound.port == port) {
        if let Some(old) = bound.take() {
            old.task.abort();
            let _ = old.task.await;
        }
    }

    let taking = match crate::sandbox::is_confined() {
        true => 0,
        false => port,
    };

    let Some(socket) = super::bind(host.as_deref(), Some(taking)).await else {
        retire(bound.take(), Duration::ZERO);
        announce(offer, None);
        return;
    };

    let taken = socket.local_addr().map_or(port, |address| address.port());

    let task = tokio::spawn({
        let engine = engine.clone();

        async move {
            if let Err(error) = super::receive(socket, engine).await {
                tracing::warn!(?error, "Taking datagrams stopped");
            }
        }
    });

    let old = bound.replace(Bound { host, port, task });

    announce(offer, Some(taken));
    retire(old, HANDOVER);
}

/// Tell every link what to offer, if it is not what they are offering already.
fn announce(offer: &watch::Sender<Option<u16>>, port: Option<u16>) {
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
