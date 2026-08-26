//! Two mixers, in one process, joined by a real socket.
//!
//! # Why this exists at all
//!
//! Everything under `network` is tested by handing one end's output to the other
//! end's input directly, which is right for what each piece decides and says
//! nothing about the piece that carries it. The conversation — greet, offer,
//! restate, carry, withdraw, reconnect — is the part with the *ordering* in it,
//! and ordering is exactly what a direct call cannot get wrong.
//!
//! The one bug this whole feature shipped with was of that kind: the dialling end
//! registered its broadcast listeners after the greeting, so the far end's first
//! restatement of what it offered was a race. Every piece was correct. Nothing
//! that tested a piece could have found it.
//!
//! # Why not the browser suite
//!
//! That one drives two whole livemixes and is the right place for what a person
//! sees, but it runs its servers `without_audio`: no cycle runs, so there is no
//! signal to put into a port and nothing to assert about what came out. This is
//! the same two machines with the mixer left out — which is what makes it able to
//! reach in and say what the engine holds.
//!
//! # What is real here and what is not
//!
//! Real: the axum router, the `/peer` route, the websocket, the greeting, the
//! key, the protocol crate, both engines, and the link task with its own
//! reconnection. Not real: the audio thread. What a cycle would have written into
//! a handover is written by the test instead, which is the same seam the mixer
//! meets and the reason it can be.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use axum::Router;
use axum::routing::any;
use tokio::task::JoinHandle;

use crate::network::Engine;
use crate::shared::Shared;
use crate::web::PeerState;

/// How long a test waits for something the two ends have to agree on.
///
/// Generous, because what is being waited for crosses a socket and a runtime
/// this machine is also building on: a timeout tuned to a quiet laptop is a test
/// that fails on a busy one for a reason that has nothing to do with livemix.
const PATIENCE: Duration = Duration::from_secs(5);

/// One livemix, as much of it as a link needs.
pub(crate) struct Machine {
    pub(crate) shared: Shared,
    pub(crate) engine: Arc<Engine>,
    /// Where its `/peer` route is listening, once it is.
    pub(crate) address: SocketAddr,
    /// What the far end has to present to be let in.
    pub(crate) key: String,
    server: JoinHandle<()>,
    /// Trips when this machine is dropped, so an upgraded socket goes with the
    /// router that made it — the same guard `web::Closing` is.
    closing: tokio::sync::watch::Sender<bool>,
}

impl Machine {
    /// Stand one up on a port the operating system picked.
    ///
    /// A port nobody chose, because two of these run at once in one test and a
    /// number written here would be a test that fails when another one is
    /// running beside it.
    pub(crate) async fn start() -> Result<Machine> {
        let config = crate::config::Config::new();
        let shared = Shared::from_config(&config).context("standing up shared state")?;

        // The same call the application makes at startup, and for the same
        // reason: a machine with no key refuses everybody, so a test that
        // skipped this would be testing the refusal.
        shared.shared().ensure_peer_key();

        let key = shared
            .shared()
            .peer_config()
            .key
            .context("a machine with no key")?;

        let engine = Arc::new(Engine::default());
        let (closing, closed) = tokio::sync::watch::channel(false);

        let router = Router::new().route(
            "/peer",
            any(super::handler).with_state(PeerState {
                shared: shared.clone(),
                engine: engine.clone(),
                closed,
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .context("binding a peer socket")?;

        let address = listener.local_addr().context("reading the bound address")?;

        // With the connection info, because `/peer` reads where a caller is
        // reaching it from: that address is the only one datagrams are ever sent
        // to. See `peer::serve::handler`.
        let server = tokio::spawn(async move {
            let service = router.into_make_service_with_connect_info::<SocketAddr>();
            let _ = axum::serve(listener, service).await;
        });

        Ok(Machine {
            shared,
            engine,
            address,
            key,
            server,
            closing,
        })
    }

    /// What this machine is, as the machines it is joined to know it.
    pub(crate) fn machine(&self) -> Option<api::MachineId> {
        self.shared.shared().peer_config().machine
    }

    /// Dial `far` from this machine, and keep the link up until the answer is
    /// dropped.
    ///
    /// A link rather than the supervisor, because a test says which machines are
    /// joined rather than storing rows and waiting for a pass to notice: what
    /// the pass does is asserted where it is decided.
    pub(crate) fn join(&self, far: &Machine) -> Link {
        let id = api::PeerId::random();

        let peer = api::Peer {
            address: api::Bind {
                host: far.address.ip().to_string(),
                port: far.address.port(),
            },
            key: far.key.clone(),
            name: None,
        };

        // **Stored as well as dialled.** The row is not decoration: where a link
        // stands is reported against the peers this machine is *configured*
        // with, so a link dialled without one is a link nothing can be asked
        // about. It is also what the supervisor would have read to start this
        // task at all.
        if let Some(payload) = peer.encode() {
            self.shared
                .shared()
                .set_config(api::Peer::key_of(id), payload);
        }

        let shared = self.shared.clone();
        let engine = self.engine.clone();

        let task = tokio::spawn(async move {
            if let Err(error) = super::link::dial(&shared, &engine, id, &peer).await {
                tracing::debug!(?error, "A link in a test stopped");
            }
        });

        Link { id, task }
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        // The same two halves a server going away has: the socket the router
        // owns, and the ones it does not.
        let _ = self.closing.send(true);
        self.server.abort();
    }
}

/// One dialled link, for as long as it is held.
pub(crate) struct Link {
    /// This machine's own name for it, which is what its state is reported
    /// under.
    pub(crate) id: api::PeerId,
    task: JoinHandle<()>,
}

impl Drop for Link {
    fn drop(&mut self) {
        // What a row being deleted does: the task goes, and the socket it was
        // holding open goes with it.
        self.task.abort();
    }
}

/// Wait until `f` answers true, or fail saying what was being waited for.
///
/// Polled rather than woken, because what is being waited for is two machines
/// agreeing and there is no one signal that means it: the alternative is a
/// notification per thing a test might want, invented for the test.
pub(crate) async fn until(what: &str, mut f: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + PATIENCE;

    while tokio::time::Instant::now() < deadline {
        if f() {
            return;
        }

        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    panic!("timed out waiting for {what}");
}

/// Two machines, joined both ways round.
///
/// **One dials and one answers, and that difference is the point of returning
/// both.** A link is symmetric once it is up, and the only way to know that is
/// true is to assert the same things from each end.
pub(crate) struct Joined {
    pub(crate) dialling: Machine,
    pub(crate) answering: Machine,
    /// Held, because dropping it takes the link down; see [`Link`].
    pub(crate) link: Link,
}

impl Joined {
    /// Stand two up and wait until they have greeted each other.
    pub(crate) async fn start() -> Result<Joined> {
        let dialling = Machine::start().await?;
        let answering = Machine::start().await?;
        let link = dialling.join(&answering);

        let state = {
            let shared = dialling.shared.clone();
            let id = link.id;

            move || {
                shared
                    .shared()
                    .peer_states()
                    .iter()
                    .any(|link| link.id == id && link.state == api::PeerState::Connected)
            }
        };

        until("the two machines to greet each other", state).await;

        Ok(Joined {
            dialling,
            answering,
            link,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Joined;

    /// **Two machines greet each other over a real socket.** The harness's own
    /// test, and the floor everything else here stands on: if this fails,
    /// nothing below it means anything.
    #[tokio::test]
    async fn two_machines_greet() {
        let joined = Joined::start().await.expect("two machines");

        // Each learned what the other *is*, which is what anything stored
        // against the far machine is keyed by — and the end that answered has no
        // row for the end that dialled, so the greeting is the only place it
        // could have come from.
        assert!(joined.dialling.machine().is_some());
        assert!(joined.answering.machine().is_some());
        assert_ne!(joined.dialling.machine(), joined.answering.machine());
    }
}
