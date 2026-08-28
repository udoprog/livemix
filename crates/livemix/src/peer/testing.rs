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
use axum::serve::ListenerExt;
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
    /// The socket this machine takes datagrams on, while it takes any.
    datagrams: Option<AbortOnDrop>,
    /// What its links offer a far end, standing in for `network::taking`.
    ///
    /// The harness binds its own socket rather than running that supervisor, so
    /// this is where the port it picked is published. Held here rather than
    /// handed out, because a watch with no sender left alive is one whose
    /// receivers see it close.
    offer: tokio::sync::watch::Sender<Option<u16>>,
    /// The server, while there is one.
    ///
    /// An `Option` because a machine can be stopped and started again on the
    /// same address, which is what a far end going away and coming back *is*:
    /// keeping the address and the state is what makes it the same machine
    /// rather than a different one answering.
    server: Option<Running>,
}

/// A task that is stopped when the thing holding it goes.
struct AbortOnDrop(JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// One running `/peer` server.
struct Running {
    task: JoinHandle<()>,
    /// Trips when the machine stops, so an upgraded socket goes with the router
    /// that made it — the same guard `web::Closing` is.
    closing: tokio::sync::watch::Sender<bool>,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.closing.send(true);
        self.task.abort();
    }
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

        // Standing in for `network::taking`, which this harness does not run: it
        // binds its own socket, so this is where the port it picked is
        // published. Made before the router because both ends of a link read
        // it — this one to answer with, and to say when it moves.
        let offer = tokio::sync::watch::Sender::new(None);

        let router = Router::new().route(
            "/peer",
            any(super::handler).with_state(PeerState {
                shared: shared.clone(),
                engine: engine.clone(),
                taking: offer.subscribe(),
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
        // Told not to wait, for the reason the server itself is; see
        // `web::serve`. Inlined rather than behind a helper because the
        // connection info is implemented for the *concrete* wrapper, so a
        // helper's `impl Listener` loses exactly what the route needs.
        let listener = listener.tap_io(|stream| {
            let _ = stream.set_nodelay(true);
        });

        let task = tokio::spawn(async move {
            let service = router.into_make_service_with_connect_info::<SocketAddr>();
            let _ = axum::serve(listener, service).await;
        });

        Ok(Machine {
            shared,
            engine,
            address,
            key,
            server: Some(Running { task, closing }),
            datagrams: None,
            offer,
        })
    }

    /// Take this machine's server away, leaving everything it knows.
    ///
    /// **What a far end going away actually is**, and the only honest way to
    /// produce one: a link that is *told* the other end has gone is a link being
    /// handed the answer these tests exist to check it works out.
    pub(crate) fn stop(&mut self) {
        self.server = None;
    }

    /// Put it back, on the address it had.
    ///
    /// The same address and the same state, which is what makes it the same
    /// machine rather than a different one answering: a link comes back to the
    /// key it was joined with and the ports it was offered.
    pub(crate) async fn start_again(&mut self) -> Result<()> {
        let (closing, closed) = tokio::sync::watch::channel(false);

        let router = Router::new().route(
            "/peer",
            any(super::handler).with_state(PeerState {
                shared: self.shared.clone(),
                engine: self.engine.clone(),
                taking: self.offer.subscribe(),
                closed,
            }),
        );

        let listener = tokio::net::TcpListener::bind(self.address)
            .await
            .context("binding the peer socket again")?;

        let listener = listener.tap_io(|stream| {
            let _ = stream.set_nodelay(true);
        });

        let task = tokio::spawn(async move {
            let service = router.into_make_service_with_connect_info::<SocketAddr>();
            let _ = axum::serve(listener, service).await;
        });

        self.server = Some(Running { task, closing });
        Ok(())
    }

    /// Where one of this machine's links stands, as it reports it.
    pub(crate) fn state_of(&self, link: &Link) -> Option<api::PeerState> {
        self.shared
            .shared()
            .peer_states()
            .into_iter()
            .find(|held| held.id == link.id)
            .map(|held| held.state)
    }

    /// Put a MIDI port on this desk, and answer what it is called.
    ///
    /// The name rather than the identifier, because the name is what crosses: an
    /// offer carries the offering end's own word for a port, and the far end has
    /// no way to say anything about the identifier behind it. Which is the whole
    /// point — a test that looked one up by identifier would be reaching across
    /// a boundary the feature does not have.
    pub(crate) fn add_midi_port(&self, direction: api::Direction) -> String {
        let state = self.shared.shared();
        state.add_port(direction, api::Kind::Mono, api::Signal::Midi);

        let ports = state.ports().lock();

        ports
            .values()
            .filter(|port| port.direction == direction)
            .max_by_key(|port| port.order)
            .map(|port| port.name.clone())
            .expect("a port that was just added")
    }

    /// Which stream one of *this* machine's own ports is offered on, by name.
    ///
    /// `None` until the offer has been made, which is what a test waits on: an
    /// offer goes out on the link's own clock rather than when the port appears.
    pub(crate) fn offered_as(&self, name: &str) -> Option<crate::network::Stream> {
        let state = self.shared.shared();
        let ports = state.ports().lock();

        let port = ports
            .values()
            .find(|port| port.name == name)
            .map(|port| port.id)?;

        drop(ports);

        self.engine
            .own()
            .into_iter()
            .find(|&(_, held, _)| held == port)
            .map(|(stream, ..)| stream)
    }

    /// Which stream a port the *far* end offered arrived on, by the name it was
    /// offered under.
    ///
    /// Found the way the thing that wires one finds it: a port in the patchbay,
    /// matched on what it says about itself, turned into a stream by the engine.
    /// A test that reached into the tables directly would be testing a lookup
    /// nothing uses.
    pub(crate) fn heard_as(&self, name: &str) -> Option<crate::network::Stream> {
        let state = self.shared.shared();
        let ports = state.graph_ports().lock();

        let id = ports
            .values()
            .find(|port| port.name() == Some(name))
            .map(|port| port.id)?;

        drop(ports);
        self.engine.stream_at(id)
    }

    /// Say what this desk's graph is running at.
    ///
    /// **Audio is not offered until the graph has said**, because an offer made
    /// against a guessed rate is one the far end refuses and then has to be told
    /// about again. There is no audio thread here, so the test says it — which
    /// is the same seam the backend writes through.
    pub(crate) fn clocked_at(&self, rate: u32, frames: u32) {
        let state = self.shared.shared();
        state.set_graph_rate(rate);
        state.set_graph_quantum(frames);
    }

    /// Put an audio port on this desk, and answer what it is called.
    pub(crate) fn add_audio_port(&self, direction: api::Direction) -> String {
        let state = self.shared.shared();
        state.add_port(direction, api::Kind::Mono, api::Signal::Audio);

        let ports = state.ports().lock();

        ports
            .values()
            .filter(|port| port.direction == direction)
            .max_by_key(|port| port.order)
            .map(|port| port.name.clone())
            .expect("a port that was just added")
    }

    /// Take datagrams on a port the operating system picked, and answer which.
    ///
    /// Bound *before* the port is stored, because the number is the socket's to
    /// tell us: a test that picked one would be a test that fails when something
    /// else on the machine picked the same. This is the same two steps the
    /// application takes, in the same order.
    ///
    /// Must be called before joining, since where a machine takes datagrams is
    /// settled in one exchange as the link comes up.
    pub(crate) async fn take_datagrams(&mut self) -> Result<u16> {
        let socket = crate::network::bind(None, Some(0))
            .await
            .context("binding a datagram socket")?;

        let port = socket
            .local_addr()
            .context("reading the datagram address")?
            .port();

        self.say_datagrams(Some(port));

        let engine = self.engine.clone();

        self.datagrams = Some(AbortOnDrop(tokio::spawn(async move {
            let _ = crate::network::receive(socket, engine).await;
        })));

        Ok(port)
    }

    /// Say this machine takes datagrams on `port`, binding nothing.
    ///
    /// What a firewall that drops them looks like from the far end: a port
    /// offered, nothing listening, and no way for either end to be told — which
    /// is the case the whole fallback exists for.
    pub(crate) fn say_datagrams(&self, port: Option<u16>) {
        let state = self.shared.shared();
        let mut config = state.peer_config();
        config.datagrams = port;

        if let Some(payload) = config.encode() {
            state.set_config(api::PeerConfig::KEY, payload);
        }

        // Published as well as stored, because a link offers what is *bound*
        // rather than what is written down. In the application these are two
        // steps taken by `network::taking`; here the harness is both.
        let _ = self.offer.send_replace(port);
    }

    /// Whether one of this machine's links is carrying over datagrams, as it
    /// reports it.
    pub(crate) fn fast(&self, link: &Link) -> bool {
        self.shared
            .shared()
            .peer_states()
            .into_iter()
            .any(|held| held.id == link.id && held.fast)
    }

    /// What one of this machine's links has failed to carry, as it reports it.
    pub(crate) fn faults_of(&self, link: &Link) -> api::PeerFaults {
        self.shared
            .shared()
            .peer_states()
            .into_iter()
            .find(|held| held.id == link.id)
            .map(|held| held.faults)
            .unwrap_or_default()
    }

    /// Put a control surface on this desk and share it, answering the control
    /// port it is heard on — which is what the far end takes up and what every
    /// mapping over there names.
    ///
    /// **Three things, because a shared surface is three things now.** A
    /// control port to hear it on, named so the far end has something to draw;
    /// a feedback port paired to it by the same rule, which is what "it has
    /// motors" means and so what makes driving it something to offer; and the
    /// share flag on the control port, which is what puts it on the wire.
    pub(crate) fn share_surface(&self, name: &str) -> api::PortId {
        let state = self.shared.shared();
        let rule = api::Rule::parse(&format!("node.name = {name:?}")).expect("a rule");

        let ear = state.add_control_port(api::Direction::Input);
        let mouth = state.add_control_port(api::Direction::Output);

        for (port, direction) in [
            (ear, api::Direction::Input),
            (mouth, api::Direction::Output),
        ] {
            state.graph_links().lock().insert(
                api::GraphLinkId::random(),
                crate::shared::GraphLink {
                    port,
                    channel: 0,
                    direction,
                    rule: rule.clone(),
                    enabled: true,
                },
            );
        }

        // Named on the ear alone: what the far end is offered is the port it
        // will listen on, and the feedback port is reached through it rather
        // than drawn beside it.
        state.set_port_config(
            ear,
            api::ConfigField::Name.key(),
            api::Value::from(name.to_owned()),
        );

        state.set_port_config(ear, api::ConfigField::Advertise.key(), api::Value::i64(1));

        ear
    }

    /// What one machine another one is sharing looks like from here.
    pub(crate) fn shared_device(&self, name: &str) -> Option<api::SharedDevice> {
        self.shared
            .shared()
            .shared_devices()
            .lock()
            .iter()
            .find(|device| device.name == name)
            .cloned()
    }

    /// Take up a surface another machine is sharing, and answer the control
    /// port this desk will hear it on.
    ///
    /// **A control port somebody made, which is what the settings page now
    /// asks for.** This used to draw a random identifier, which was safe while
    /// what it named was a device; everything downstream names a port, and a
    /// port is something on the desk.
    pub(crate) fn take_up(&self, device: &api::SharedDevice) -> api::PortId {
        let local = self
            .shared
            .shared()
            .add_control_port(api::Direction::Input);

        let payload = api::Subscription {
            local,
            driving: false,
        }
        .encode()
        .expect("a subscription encodes");

        self.shared
            .shared()
            .set_config(api::Subscription::key(device.machine, device.port), payload);

        local
    }

    /// Ask to drive one this desk has taken up.
    pub(crate) fn drive(&self, device: &api::SharedDevice, local: api::PortId) {
        let payload = api::Subscription {
            local,
            driving: true,
        }
        .encode()
        .expect("a subscription encodes");

        self.shared
            .shared()
            .set_config(api::Subscription::key(device.machine, device.port), payload);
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
        let taking = self.offer.subscribe();

        let task = tokio::spawn(async move {
            if let Err(error) = super::link::dial(&shared, &engine, id, &peer, taking).await {
                tracing::debug!(?error, "A link in a test stopped");
            }
        });

        Link { id, task }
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

/// How long one run takes to cross, over many runs.
///
/// **The worst one, not the average**, because what a person hears is the worst
/// one: a path that is quick nine times in ten and slow once is a path with an
/// audible fault in it, and an average hides exactly that.
pub(crate) struct Crossing {
    pub(crate) worst: Duration,
    pub(crate) total: Duration,
    pub(crate) runs: u32,
    /// The very first one, kept apart.
    ///
    /// A cost paid once while a link warms up is a different problem from one
    /// paid on every run, and an aggregate that mixed them would hide whichever
    /// of the two is actually there.
    pub(crate) first: Duration,
}

impl Crossing {
    pub(crate) fn typical(&self) -> Duration {
        self.total / self.runs.max(1)
    }
}

impl core::fmt::Display for Crossing {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "first {:?}, then {} runs: worst {:?}, typical {:?}",
            self.first,
            self.runs,
            self.worst,
            self.typical()
        )
    }
}

/// Send `runs` runs one at a time, waiting for each, and say how long they took.
///
/// One at a time on purpose: what is being measured is how long a run takes to
/// get there, and a pipeline of them measures throughput instead — which is not
/// what a desk is waiting on.
pub(crate) async fn crossing(
    engine: &Engine,
    tx: &mut crate::network::Sender,
    rx: &mut crate::network::Receiver,
    runs: u32,
) -> Crossing {
    let mut worst = Duration::ZERO;
    let mut total = Duration::ZERO;
    let mut first = Duration::ZERO;

    for at in 0..runs {
        let sent = tokio::time::Instant::now();
        assert!(tx.send(&[0xb0, 7, (at % 128) as u8]));

        // **Rung, because a cycle rings.** There is no audio thread here, so the
        // test stands in for one — and it has to stand in for all of it: a
        // handover written into without the bell being rung is a run that waits
        // for the backstop, which is what this measures and would otherwise
        // measure by accident.
        engine.ring();

        let mut arrived = false;

        until("a run to cross", || {
            rx.drain(&mut |_| arrived = true);
            arrived
        })
        .await;

        let took = sent.elapsed();

        if at == 0 {
            first = took;
            continue;
        }

        worst = worst.max(took);
        total += took;
    }

    Crossing {
        worst,
        total,
        runs: runs.saturating_sub(1),
        first,
    }
}

/// Wait until `f` answers true, or fail saying what was being waited for.
///
/// Polled rather than woken, because what is being waited for is two machines
/// agreeing and there is no one signal that means it: the alternative is a
/// notification per thing a test might want, invented for the test.
pub(crate) async fn until(what: &str, mut f: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + PATIENCE;

    // **Yield before sleeping**, because a timer is what a latency measurement
    // would otherwise be quantised by: tokio's rounds up to about a millisecond,
    // so a test that slept between polls could not see anything faster than that
    // and would report the timer's granularity as though it were livemix's.
    //
    // A few hundred turns is worth microseconds of spinning and covers anything
    // this is timing; after that it is waiting for something slow and a sleep is
    // the polite way to do it.
    for _ in 0..50_000 {
        if f() {
            return;
        }

        tokio::task::yield_now().await;
    }

    while tokio::time::Instant::now() < deadline {
        if f() {
            return;
        }

        tokio::time::sleep(Duration::from_millis(1)).await;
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
    ///
    /// Never read, and that is what it is for: a test that let this go would be
    /// a test whose link went away underneath it.
    #[allow(dead_code, reason = "held so the link outlives the test")]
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
    use super::{Joined, until};

    /// Everything one handover has to hand over.
    fn drained(rx: &mut crate::network::Receiver) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        rx.drain(&mut |message| out.push(message.to_vec()));
        out
    }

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

    /// **A run put in one end comes out the other, over a socket.** The
    /// conversation rather than the pieces: the pieces are covered, and what
    /// this says is that they happen in an order that works — which is the only
    /// thing a socket adds and the only thing a direct call cannot get wrong.
    ///
    /// Read through the seam the bridge reads through, deliberately. The sending
    /// end takes the writing half of its own offer and the receiving end claims
    /// the reading half of what it heard, which is what the control plane does
    /// on each side; a test that reached into the tables would be asserting a
    /// path nothing takes.
    #[tokio::test]
    async fn a_run_crosses_a_real_socket() {
        let joined = Joined::start().await.expect("two machines");

        // Something to offer. A port on the desk is the whole gesture: an offer
        // is one of this desk's own ports, so nothing else has to be said.
        let name = joined.dialling.add_midi_port(api::Direction::Output);

        // The offer goes out on the link's own clock rather than when the port
        // appears, so both ends are waited for.
        let mine = {
            let machine = &joined.dialling;
            let name = name.clone();
            move || machine.offered_as(&name).is_some()
        };

        until("the port to be offered", mine).await;

        let theirs = {
            let machine = &joined.answering;
            let name = name.clone();
            move || machine.heard_as(&name).is_some()
        };

        until("the offer to be heard", theirs).await;

        let ours = joined.dialling.offered_as(&name).expect("an offer");
        let far = joined.answering.heard_as(&name).expect("what was heard");

        // **The two ends name the same pipe differently and that is correct.**
        // Each numbers what it offers, so the receiving end holds it under
        // "theirs" — and reading the two as one number is the failure the flag
        // on every frame exists to prevent.
        assert_eq!(ours.offered, crate::network::Offered::Here);
        assert_eq!(far.offered, crate::network::Offered::There);
        assert_eq!(ours.stream, far.stream);

        let mut tx = joined
            .dialling
            .engine
            .write(ours)
            .expect("somewhere to write");
        let mut rx = joined
            .answering
            .engine
            .claim(far)
            .expect("something to read");

        assert!(tx.send(&[0x90, 60, 100]));
        assert!(tx.send(&[0x80, 60, 0]));

        let mut got = Vec::new();

        until("the run to arrive", || {
            got.extend(drained(&mut rx));
            got.len() == 2
        })
        .await;

        assert_eq!(got, [vec![0x90, 60, 100], vec![0x80, 60, 0]]);
    }

    /// **And the other way round, with neither end configured as the sender.** A
    /// link is symmetric once it is up, and a test that carried one direction is
    /// one a half-built implementation passes — which is the whole risk on a
    /// path where the two ends are not the same shape underneath.
    #[tokio::test]
    async fn a_run_crosses_the_other_way() {
        let joined = Joined::start().await.expect("two machines");

        // Offered by the end that *answered*, which is the end with no row for
        // the machine it is talking to and the end that can only broadcast.
        let name = joined.answering.add_midi_port(api::Direction::Output);

        let mine = {
            let machine = &joined.answering;
            let name = name.clone();
            move || machine.offered_as(&name).is_some()
        };

        until("the port to be offered", mine).await;

        let theirs = {
            let machine = &joined.dialling;
            let name = name.clone();
            move || machine.heard_as(&name).is_some()
        };

        until("the offer to be heard", theirs).await;

        let ours = joined.answering.offered_as(&name).expect("an offer");
        let far = joined.dialling.heard_as(&name).expect("what was heard");

        let mut tx = joined
            .answering
            .engine
            .write(ours)
            .expect("somewhere to write");

        let mut rx = joined
            .dialling
            .engine
            .claim(far)
            .expect("something to read");

        assert!(tx.send(&[0xb0, 7, 64]));

        let mut got = Vec::new();

        until("the run to arrive", || {
            got.extend(drained(&mut rx));
            !got.is_empty()
        })
        .await;

        assert_eq!(got, [vec![0xb0, 7, 64]]);
    }

    /// **The far end's *first* restatement is heard.**
    ///
    /// The regression for the one bug this feature shipped with: the dialling
    /// end used to register its broadcast listeners *after* the greeting, and a
    /// broadcast reaches nobody who is not already listening. The far end
    /// restates everything the moment it has welcomed somebody, so what was lost
    /// was the first statement of what it offers — and the next one comes only
    /// when something over there moves, which may be never.
    ///
    /// **Set up so that never is the case.** The answering machine has its port
    /// before the link exists and nothing touches it afterwards, so there is
    /// exactly one restatement to hear. A test that added the port after the
    /// link came up would pass either way, because adding it is itself the thing
    /// that moves.
    ///
    /// Checked by hand against the old order, which is the only way to know a
    /// regression test regresses: with the listeners moved back after the
    /// greeting this times out, and it does so because the far end now says what
    /// it offers *in the same breath as the welcome* rather than on the next
    /// turn of a clock. While the statement waited on a tick the race was two
    /// milliseconds wide and one process always won it — which is to say the
    /// test would have passed either way, and been a test of nothing.
    #[tokio::test]
    async fn the_first_restatement_is_heard() {
        let answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");

        // Before anybody has dialled, which is the whole point.
        let name = answering.add_midi_port(api::Direction::Output);

        let link = dialling.join(&answering);

        let heard = {
            let dialling = &dialling;
            let name = name.clone();
            move || dialling.heard_as(&name).is_some()
        };

        until("the first restatement to be heard", heard).await;

        // And it is the port that was there before the link, drawn as something
        // to take from: what the far end sends arrives as a source.
        let state = dialling.shared.shared();
        let ports = state.graph_ports().lock();

        let port = ports
            .values()
            .find(|port| port.name() == Some(name.as_str()))
            .expect("the port that was offered");

        assert_eq!(port.direction, api::Direction::Output);

        drop(ports);
        drop(link);
    }

    /// **A link that comes back is a new conversation.**
    ///
    /// A reconnection is not a pause. Whatever a stream meant on the socket that
    /// dropped it does not mean now, so the identifiers are new and the
    /// handovers start empty — which is what stops a chord that was in flight
    /// when the far end went from arriving after it came back, minutes later, as
    /// music from a moment that has passed.
    ///
    /// What survives is what is *stored*: the row, and so the link itself, which
    /// comes back on its own with nobody re-configuring anything.
    #[tokio::test]
    async fn a_link_that_comes_back_is_a_new_conversation() {
        let mut answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");

        let name = answering.add_midi_port(api::Direction::Output);
        let link = dialling.join(&answering);

        let heard = {
            let dialling = &dialling;
            let name = name.clone();
            move || dialling.heard_as(&name).is_some()
        };

        until("the offer to be heard", heard).await;
        let before = dialling.heard_as(&name).expect("what was heard");

        // Something waiting to go when the far end disappears.
        let ours = answering.offered_as(&name).expect("an offer");
        let mut tx = answering.engine.write(ours).expect("somewhere to write");

        answering.stop();

        until("the link to report it is down", || {
            dialling.state_of(&link) == Some(api::PeerState::Down)
        })
        .await;

        // Played into a handover whose conversation has ended. It goes nowhere,
        // and the point is that it goes nowhere *later* as well.
        assert!(tx.send(&[0x90, 60, 100]));

        answering
            .start_again()
            .await
            .expect("the machine comes back");

        until("the link to come back on its own", || {
            dialling.state_of(&link) == Some(api::PeerState::Connected)
        })
        .await;

        // The offer is made again, and it is a *different* stream: the far end
        // numbers from one on a socket it has never spoken on.
        until("the offer to be heard again", {
            let dialling = &dialling;
            let name = name.clone();
            move || {
                dialling
                    .heard_as(&name)
                    .is_some_and(|now| now.link != before.link)
            }
        })
        .await;

        let after = dialling.heard_as(&name).expect("what was heard again");

        assert_ne!(before.link, after.link, "a new socket kept the old link");
        assert_eq!(after.stream, peer::StreamId::new(1), "it did not renumber");

        // **And nothing from before the outage arrives.** The handover the note
        // went into belonged to a conversation that has ended; what is claimable
        // now is a different one, and it is empty.
        let mut rx = dialling.engine.claim(after).expect("something to read");
        let mut got = Vec::new();
        rx.drain(&mut |message| got.push(message.to_vec()));

        assert!(got.is_empty(), "a chord from before the outage arrived");

        drop(link);
    }

    /// **A run put in after the far end came back comes out the other side.**
    ///
    /// The two tests above stop either side of this gap and nothing joined
    /// them: [`a_run_crosses_a_real_socket`] carries a run over a link that was
    /// never interrupted, and
    /// [`a_link_that_comes_back_is_a_new_conversation`] asserts what does *not*
    /// arrive across an outage. So what was covered was silence before the
    /// reconnection and silence after it, and nothing said the thing a person
    /// actually cares about: that it works again.
    ///
    /// **The point is the stored rule surviving, not the link surviving.** The
    /// link is pinned elsewhere. A reconnection hands out a new `LinkId` and
    /// renumbers streams from one, so a rule naming the far end's port has to
    /// resolve *through that renumbering* to a pipe that carries — and every
    /// identifier it was written against is stale by then. A test that reached
    /// for the old offer would be asserting the conversation that ended.
    #[tokio::test]
    async fn a_rule_still_carries_after_the_far_end_comes_back() {
        let mut answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");

        let name = answering.add_midi_port(api::Direction::Output);
        let link = dialling.join(&answering);

        until("the offer to be heard", {
            let dialling = &dialling;
            let name = name.clone();
            move || dialling.heard_as(&name).is_some()
        })
        .await;

        let before = dialling.heard_as(&name).expect("what was heard");

        answering.stop();

        until("the link to report it is down", || {
            dialling.state_of(&link) == Some(api::PeerState::Down)
        })
        .await;

        answering
            .start_again()
            .await
            .expect("the machine comes back");

        until("the link to come back on its own", || {
            dialling.state_of(&link) == Some(api::PeerState::Connected)
        })
        .await;

        // Waited for by the *link* moving rather than by the offer merely being
        // present: the old one is still in hand until it is replaced, so a test
        // that waited for `is_some` would go on holding the dead conversation
        // and would pass while carrying nothing.
        until("the offer to be made again", {
            let dialling = &dialling;
            let name = name.clone();
            move || {
                dialling
                    .heard_as(&name)
                    .is_some_and(|now| now.link != before.link)
            }
        })
        .await;

        let far = dialling.heard_as(&name).expect("what was heard again");

        // Both ends resolved again from what is *stored*, which is the whole
        // assertion: the rule named a port, and it still names one.
        let ours = answering.offered_as(&name).expect("an offer");

        let mut tx = answering.engine.write(ours).expect("somewhere to write");
        let mut rx = dialling.engine.claim(far).expect("something to read");

        assert!(tx.send(&[0x90, 60, 100]));
        assert!(tx.send(&[0x80, 60, 0]));

        let mut got = Vec::new();

        until("the run to arrive over the new socket", || {
            got.extend(drained(&mut rx));
            got.len() == 2
        })
        .await;

        assert_eq!(got, [vec![0x90, 60, 100], vec![0x80, 60, 0]]);

        drop(link);
    }

    /// **A socket that has gone takes its box out of the patchbay; a peer that
    /// is merely down keeps it.**
    ///
    /// Two rules that look alike and are opposite, and the difference is which
    /// end is asking. The end that *dialled* keeps the ports, because it has a
    /// row: a rule naming one has to survive the far end being switched off, or
    /// a network hiccup silently unpatches a desk. The end that *answered* never
    /// configured anything, so when the socket goes there is nothing left for
    /// its ports to belong to.
    #[tokio::test]
    async fn a_socket_that_has_gone_takes_its_box_with_it() {
        let answering = super::Machine::start().await.expect("a machine");
        let mut dialling = super::Machine::start().await.expect("a machine");

        // Offered by the end that dialled, so it is the *answering* end that
        // draws a box for it — the end with no row.
        let name = dialling.add_midi_port(api::Direction::Output);
        let link = dialling.join(&answering);

        let drawn = |machine: &super::Machine, name: String| {
            let state = machine.shared.shared();
            let ports = state.graph_ports().lock();
            ports
                .values()
                .any(|port| port.name() == Some(name.as_str()))
        };

        until("the answering end to draw the box", {
            let answering = &answering;
            let name = name.clone();
            move || drawn(answering, name.clone())
        })
        .await;

        // The dialling end goes. Its socket is the one the answering end was
        // holding, so that end is the one that has to notice.
        dialling.stop();
        drop(link);

        until("the answering end to take the box down", {
            let answering = &answering;
            let name = name.clone();
            move || !drawn(answering, name.clone())
        })
        .await;

        // And nothing of that link is left being carried: a stream is only
        // meaningful on the socket it was offered on.
        assert!(
            answering.heard_as(&name).is_none(),
            "a stream outlived the conversation it was offered in"
        );
    }

    /// **A peer that is down keeps its ports**, which is the other half of the
    /// rule above and the one a desk depends on: what is stored is the name, not
    /// the connection, so a rule naming a peer's port has to still be naming
    /// something when the far end is switched off.
    #[tokio::test]
    async fn a_peer_that_is_down_keeps_its_ports() {
        let mut answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");

        let name = answering.add_midi_port(api::Direction::Output);
        let link = dialling.join(&answering);

        until("the offer to be heard", {
            let dialling = &dialling;
            let name = name.clone();
            move || dialling.heard_as(&name).is_some()
        })
        .await;

        answering.stop();

        until("the link to report it is down", || {
            dialling.state_of(&link) == Some(api::PeerState::Down)
        })
        .await;

        // Still there, and still named the same thing — which is what a stored
        // rule matches on.
        let state = dialling.shared.shared();
        let ports = state.graph_ports().lock();

        assert!(
            ports
                .values()
                .any(|port| port.name() == Some(name.as_str())),
            "a peer being switched off unpatched the desk"
        );

        drop(ports);
        drop(link);
    }

    /// **A surface on one machine moves a fader on another, over a socket.**
    ///
    /// The arc the whole feature is for, with a network in the middle: shared on
    /// one desk, taken up on the other, learned onto a control there, and moved.
    /// What crosses is a *device* rather than a signal — the events with the
    /// identity still on them — which is the only form a mapping can name, and
    /// the reason sharing exists beside wiring.
    #[tokio::test]
    async fn a_surface_on_another_machine_moves_a_fader() {
        let joined = Joined::start().await.expect("two machines");

        // Plugged into the machine that answered, which is the end with no row
        // for the one it is talking to: the harder way round.
        let device = joined.answering.share_surface("Keys");

        until("the share to be heard", {
            let dialling = &joined.dialling;
            move || dialling.shared_device("Keys").is_some()
        })
        .await;

        let shared = joined
            .dialling
            .shared_device("Keys")
            .expect("a shared device");
        let local = joined.dialling.take_up(&shared);

        // Something to learn onto, on the machine that took it up.
        let state = joined.dialling.shared.shared();
        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        let port = *state.ports().lock().keys().next().expect("a port");

        let control = api::ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        };

        state.arm_midi_learn(control);

        // Turned on the machine it is plugged into. Everything from here is the
        // ordinary path: `on_midi_message` on that end, over the link, and
        // `on_midi_message` again on this one under the name this desk knows it
        // by.
        let turn = |value: u8| {
            joined
                .answering
                .shared
                .shared()
                .on_midi_message(device, &[0xb0, 7, value]);
        };

        // **Turned until it lands, because nothing here is acknowledged.**
        // Nothing is carried for a device nobody has asked for, and the ask
        // crosses on the link's own clock — so the first turn may be a moment
        // early. A surface sends continuously and this is what that looks like;
        // waiting on a handshake instead would mean inventing one for the test.
        until("the mapping to be learned", || {
            turn(64);
            !state.midi_mappings().is_empty()
        })
        .await;

        let mappings = state.midi_mappings();
        assert_eq!(mappings.len(), 1);

        // **Under the name this desk knows it by**, not the sharing machine's:
        // two machines number their devices separately.
        assert_eq!(mappings[0].1.port, local);

        // Put the fader somewhere that is not where it ships, so what is
        // asserted below is a move and not the default.
        state.apply_control(control, 500);
        assert_eq!(state.ports().lock()[&port].state.gain, 0.25);

        // The knob is at the top and the fader is half way, so the first message
        // moves nothing — a knob untouched since the mapping was made says where
        // it *is*. Turning it down crosses, and from there it is driving.
        until("the fader to follow the surface", || {
            turn(127);
            turn(0);
            state.ports().lock()[&port].state.gain == 0.0
        })
        .await;
    }

    /// **Exactly one machine drives a shared surface, and both are told the
    /// same answer.**
    ///
    /// Two mixers with different mixes feeding one motorised surface is the case
    /// that makes two subscribers worth having, and it is the case where the
    /// faders visibly fight. The claim is the sharing end's to grant, so what
    /// each subscriber draws is what it was *told* rather than what it asked
    /// for — which is the only way two of them agree.
    #[tokio::test]
    async fn one_machine_drives_a_shared_surface() {
        let answering = super::Machine::start().await.expect("a machine");
        let one = super::Machine::start().await.expect("a machine");
        let two = super::Machine::start().await.expect("a machine");

        let device = answering.share_surface("Keys");

        let first = one.join(&answering);
        let second = two.join(&answering);

        let heard = |machine: &super::Machine| machine.shared_device("Keys").is_some();

        until("both to hear the share", || heard(&one) && heard(&two)).await;

        // Both take it up, which any number of machines may do.
        let shared_one = one.shared_device("Keys").expect("a shared device");
        let shared_two = two.shared_device("Keys").expect("a shared device");

        let local_one = one.take_up(&shared_one);
        let local_two = two.take_up(&shared_two);

        // And both ask to drive it, which only one may.
        one.drive(&shared_one, local_one);
        two.drive(&shared_two, local_two);

        until("the sharing end to grant the claim", || {
            answering.shared.shared().driver_of(device).is_some()
        })
        .await;

        let holder = answering
            .shared
            .shared()
            .driver_of(device)
            .expect("somebody holds it");

        // **One holder, and both subscribers are told who.** Read off what each
        // was told rather than what each asked for: a machine that drew its own
        // ask would be a machine believing it won.
        until("both to be told who holds it", || {
            let one = one
                .shared_device("Keys")
                .and_then(|device| device.driven_by);
            let two = two
                .shared_device("Keys")
                .and_then(|device| device.driven_by);

            one == Some(holder) && two == Some(holder)
        })
        .await;

        // And it is one of the two that asked, rather than nobody or both.
        assert!(
            holder == one.machine().expect("a machine")
                || holder == two.machine().expect("a machine"),
            "the claim went to a machine that did not ask for it"
        );

        drop(first);
        drop(second);
    }

    /// **Feedback runs back up the link, and only from the machine holding the
    /// claim.** The one thing on this wire travelling toward the machine the
    /// hardware is plugged into: a motorised fader following a mix being made
    /// somewhere else.
    ///
    /// The refusal is checked on the *sharing* side, which is the half that
    /// matters: a check only where it is asked for is one the asker could be
    /// wrong about.
    #[tokio::test]
    async fn only_the_holder_can_tell_a_shared_surface_anything() {
        let joined = Joined::start().await.expect("two machines");

        let device = joined.answering.share_surface("Keys");

        until("the share to be heard", {
            let dialling = &joined.dialling;
            move || dialling.shared_device("Keys").is_some()
        })
        .await;

        let shared = joined
            .dialling
            .shared_device("Keys")
            .expect("a shared device");
        let local = joined.dialling.take_up(&shared);

        // Told without holding the claim, which is what the check is for.
        let state = joined.dialling.shared.shared();

        until("nothing to be passed on without the claim", || {
            state.tell_shared(local, &[0xb0, 7, 64]);

            let mut waiting = Vec::new();
            joined.answering.shared.shared().take_told(&mut waiting);
            waiting.is_empty()
        })
        .await;

        // And with it.
        joined.dialling.drive(&shared, local);

        until("the claim to be granted", || {
            joined.answering.shared.shared().driver_of(device) == joined.dialling.machine()
        })
        .await;

        let mut told = Vec::new();

        until("the surface to be told where its fader is", || {
            state.tell_shared(local, &[0xb0, 7, 64]);
            joined.answering.shared.shared().take_told(&mut told);
            !told.is_empty()
        })
        .await;

        // Under the *sharing* machine's own name for it, because that is the
        // machine the hardware is plugged into and the one that will play it.
        assert_eq!(told[0].0, device);
        assert_eq!(told[0].1, vec![0xb0, 7, 64]);
    }

    /// **A run crosses over datagrams once both ends take them.**
    ///
    /// The whole of mode two end to end: negotiated on the control socket,
    /// carried on a different one, and said on the face of the link — which is
    /// the part that matters, because a link quietly not using the fast path
    /// looks exactly like one that is.
    #[tokio::test]
    async fn a_run_crosses_over_datagrams() {
        let mut answering = super::Machine::start().await.expect("a machine");
        let mut dialling = super::Machine::start().await.expect("a machine");

        // Before joining, because where a machine takes datagrams is settled in
        // one exchange as the link comes up.
        answering.take_datagrams().await.expect("a socket");
        dialling.take_datagrams().await.expect("a socket");

        let name = answering.add_midi_port(api::Direction::Output);
        let link = dialling.join(&answering);

        until("the offer to be heard", {
            let dialling = &dialling;
            let name = name.clone();
            move || dialling.heard_as(&name).is_some()
        })
        .await;

        until("the link to say it is carrying over datagrams", || {
            dialling.fast(&link)
        })
        .await;

        let ours = answering.offered_as(&name).expect("an offer");
        let far = dialling.heard_as(&name).expect("what was heard");

        let mut tx = answering.engine.write(ours).expect("somewhere to write");
        let mut rx = dialling.engine.claim(far).expect("something to read");

        assert!(tx.send(&[0x90, 60, 100]));

        let mut got = Vec::new();

        until("the run to arrive", || {
            rx.drain(&mut |message| got.push(message.to_vec()));
            !got.is_empty()
        })
        .await;

        assert_eq!(got, [vec![0x90, 60, 100]]);
        drop(link);
    }

    /// **And the same when it is the end that *answered* that moves.**
    ///
    /// The mirror of the test below, and it is a separate test rather than a
    /// parameter because the two work by different mechanisms and only one of
    /// them existed first. A websocket's ends are not the same shape: the
    /// dialling end pushes a move by asking `Datagrams` again, and the answering
    /// end cannot ask anything at all — so it broadcasts that it moved and the
    /// dialling end asks on its behalf.
    ///
    /// Without that broadcast this case simply did not work, and it is half of
    /// all links, since every link is set up from one side. It was invisible
    /// because the visible symptom is nothing: signal keeps flowing on the
    /// control socket and only the fast path is quietly lost.
    #[tokio::test]
    async fn a_datagram_port_moves_under_a_live_link_that_answered() {
        let mut answering = super::Machine::start().await.expect("a machine");
        let mut dialling = super::Machine::start().await.expect("a machine");

        let first = answering.take_datagrams().await.expect("a socket");
        dialling.take_datagrams().await.expect("a socket");

        // The port that moves is the *answering* end's, so what has to keep
        // arriving is what the dialling end sends: this desk's own port, heard
        // over there.
        let name = dialling.add_midi_port(api::Direction::Output);
        let link = dialling.join(&answering);

        until("the offer to be heard", {
            let answering = &answering;
            let name = name.clone();
            move || answering.heard_as(&name).is_some()
        })
        .await;

        until("the link to say it is carrying over datagrams", || {
            dialling.fast(&link)
        })
        .await;

        let ours = dialling.offered_as(&name).expect("an offer");
        let far = answering.heard_as(&name).expect("what was heard");

        let mut tx = dialling.engine.write(ours).expect("somewhere to write");
        let mut rx = answering.engine.claim(far).expect("something to read");

        assert!(tx.send(&[0x90, 60, 100]));

        let mut got = Vec::new();

        until("the first run to arrive", || {
            rx.drain(&mut |message| got.push(message.to_vec()));
            !got.is_empty()
        })
        .await;

        let moved_at = tokio::time::Instant::now();
        let second = answering.take_datagrams().await.expect("another socket");

        assert_ne!(first, second, "the port did not actually move");

        got.clear();

        until("a run to arrive over the moved port", || {
            tx.send(&[0x90, 62, 101]);
            rx.drain(&mut |message| got.push(message.to_vec()));

            let carried = answering
                .engine
                .datagram_last()
                .is_some_and(|at| at > moved_at.into_std());

            carried && !got.is_empty()
        })
        .await;

        assert_eq!(got[0], vec![0x90, 62, 101]);
        drop(link);
    }

    /// **A port that moves under a live link keeps carrying**, without the link
    /// being taken down to do it.
    ///
    /// This is what the setting being live *means*. Before it, the socket was
    /// bound once as livemix started and a port typed into the settings page did
    /// nothing until the next restart; the obvious way to make it apply was to
    /// restart the link, which takes the control socket down to fix the fast one
    /// and is worse than the problem.
    ///
    /// So the moving end re-offers over the socket that is already up, and the
    /// far end opens a new sender to the new port. What this asserts is the part
    /// that would silently rot: that the far end acts on an offer which has
    /// *moved* rather than only on the first one it ever saw. It opened once and
    /// never again before this, so a re-offer was answered by an end still
    /// sending where it always had, and signal stopped without anything saying
    /// so.
    ///
    /// The link is deliberately not touched between the two crossings — no
    /// rejoin, no reconnect — because a test that dropped it would pass against
    /// the very implementation this exists to rule out.
    #[tokio::test]
    async fn a_datagram_port_moves_under_a_live_link() {
        let mut answering = super::Machine::start().await.expect("a machine");
        let mut dialling = super::Machine::start().await.expect("a machine");

        answering.take_datagrams().await.expect("a socket");
        let first = dialling.take_datagrams().await.expect("a socket");

        let name = answering.add_midi_port(api::Direction::Output);
        let link = dialling.join(&answering);

        until("the offer to be heard", {
            let dialling = &dialling;
            let name = name.clone();
            move || dialling.heard_as(&name).is_some()
        })
        .await;

        until("the link to say it is carrying over datagrams", || {
            dialling.fast(&link)
        })
        .await;

        let ours = answering.offered_as(&name).expect("an offer");
        let far = dialling.heard_as(&name).expect("what was heard");

        let mut tx = answering.engine.write(ours).expect("somewhere to write");
        let mut rx = dialling.engine.claim(far).expect("something to read");

        assert!(tx.send(&[0x90, 60, 100]));

        let mut got = Vec::new();

        until("the first run to arrive", || {
            rx.drain(&mut |message| got.push(message.to_vec()));
            !got.is_empty()
        })
        .await;

        // Now move this end's port, which is what somebody typing a new one into
        // the settings page does. A fresh socket on a number the operating
        // system picked, so it is certainly not the one already agreed, and the
        // old one is closed as it is replaced.
        let moved_at = tokio::time::Instant::now();
        let second = dialling.take_datagrams().await.expect("another socket");

        assert_ne!(first, second, "the port did not actually move");

        // **A datagram that arrived after the move**, which is the assertion.
        //
        // Not that a run arrives: signal falls back to the control socket the
        // moment datagrams stop, so a run would arrive whether or not any of
        // this worked, and a test asserting only that passes against an
        // implementation which never moved the port at all. This one was written
        // that way first and did exactly that.
        got.clear();

        until("a run to arrive over the moved port", || {
            // Sent every pass rather than once. A run put in before the far end
            // has opened its new sender goes to the old port and is lost, which
            // is a real thing that happens for the moment a move takes and not
            // what this is about.
            tx.send(&[0x90, 62, 101]);
            rx.drain(&mut |message| got.push(message.to_vec()));

            let carried = dialling
                .engine
                .datagram_last()
                .is_some_and(|at| at > moved_at.into_std());

            carried && !got.is_empty()
        })
        .await;

        assert_eq!(got[0], vec![0x90, 62, 101]);

        // Still the same conversation: the link never went down, which is the
        // half of this that makes it better than restarting it.
        assert!(
            dialling.fast(&link),
            "the link stopped carrying over datagrams"
        );

        drop(link);
    }

    /// **A link that is losing signal says so on the face of the peer.**
    ///
    /// The fault this whole count exists for, and the quietest one this layer
    /// has: a link dropping runs goes on working. Most of what it is given
    /// arrives, and what does not comes out as a note that never sounded or a
    /// fader that jumped — which reads as a desk behaving strangely rather than
    /// as a network losing packets, and is the difference between an evening
    /// spent on the wire and one spent on the mix.
    ///
    /// The gap is made rather than waited for: this link is carried over a
    /// socket that does not lose anything, which is the point of it, so the only
    /// way to have a lost run here is to hand the engine the frame that follows
    /// one. Everything after that is the real path — the stream counts it, the
    /// link drains it on its own clock, and it comes back out of the same call
    /// the settings page reads.
    #[tokio::test]
    async fn a_link_that_is_losing_signal_says_so() {
        let answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");

        let name = answering.add_midi_port(api::Direction::Output);
        let link = dialling.join(&answering);

        until("the offer to be heard", {
            let dialling = &dialling;
            let name = name.clone();
            move || dialling.heard_as(&name).is_some()
        })
        .await;

        // Nothing has gone wrong yet, and a link that is carrying perfectly
        // draws no badge at all.
        assert!(
            !dialling.faults_of(&link).any(),
            "a link that had lost nothing reported a fault"
        );

        let far = dialling.heard_as(&name).expect("what was heard");

        // The fifth run of a stream that has had none, which is four that never
        // arrived: a stream begins at one, and that is what counting from one
        // is for. See `network::stream::Arriving`.
        dialling.engine.carried(
            far.link,
            &peer::Frame {
                stream: far.stream,
                mine: true,
                seq: 5,
                messages: &[3, 0, 0x90, 60, 100],
            },
        );

        // Drained by the link on a clock of its own, which is a slow one: this
        // is a number somebody reads off a page and not one anything acts on.
        until("the loss to be reported", || {
            dialling.faults_of(&link).lost == 4
        })
        .await;

        let faults = dialling.faults_of(&link);

        assert_eq!(
            (faults.late, faults.dropped),
            (0, 0),
            "a gap was reported as something other than a gap"
        );

        // Still up, and still carrying: a link that is losing signal has not
        // failed, which is exactly why nothing else would ever mention it.
        assert_eq!(
            dialling.state_of(&link),
            Some(api::PeerState::Connected),
            "losing a run took the link down"
        );

        // And the count is the conversation's total rather than the last
        // reading: asked again, it says the same thing.
        assert_eq!(
            dialling.faults_of(&link).lost,
            4,
            "the count was drained by being read"
        );
    }

    /// **A link that is offered a port nothing is listening on goes back to the
    /// control socket, and says so.**
    ///
    /// The case the whole fallback exists for: a rule nobody opened, a network
    /// that drops them. Nothing on that path is ever acknowledged, so neither
    /// end can be *told* — only the receiving end knows, and on a quiet link it
    /// has nothing to know it from, which is what the heartbeat is for.
    ///
    /// The link keeps working the whole time. What changes is only how fast.
    #[tokio::test]
    async fn a_fast_path_that_does_not_work_is_given_up_on() {
        let answering = super::Machine::start().await.expect("a machine");
        let mut dialling = super::Machine::start().await.expect("a machine");

        // A port, and nothing behind it. What a firewall looks like from here.
        answering.say_datagrams(Some(1));
        dialling.take_datagrams().await.expect("a socket");

        let name = answering.add_midi_port(api::Direction::Output);
        let link = dialling.join(&answering);

        until("the offer to be heard", {
            let dialling = &dialling;
            let name = name.clone();
            move || dialling.heard_as(&name).is_some()
        })
        .await;

        // It believed it at first, because being told a port is all there is to
        // go on.
        until("the link to try the fast path", || dialling.fast(&link)).await;

        // And then gave up on it, on its own, without anybody pressing
        // anything.
        until("the link to give up on the fast path", || {
            !dialling.fast(&link)
        })
        .await;

        // Still up, and still carrying: the fast path is an optimisation and a
        // link that could not have it is not a link that failed.
        assert_eq!(
            dialling.state_of(&link),
            Some(api::PeerState::Connected),
            "giving up on datagrams took the link down"
        );

        let ours = answering.offered_as(&name).expect("an offer");
        let far = dialling.heard_as(&name).expect("what was heard");

        let mut tx = answering.engine.write(ours).expect("somewhere to write");
        let mut rx = dialling.engine.claim(far).expect("something to read");

        assert!(tx.send(&[0xb0, 7, 64]));

        let mut got = Vec::new();

        until("the run to arrive the slow way", || {
            rx.drain(&mut |message| got.push(message.to_vec()));
            !got.is_empty()
        })
        .await;

        assert_eq!(got, [vec![0xb0, 7, 64]]);
        drop(link);
    }

    /// **A machine that takes no datagrams itself can still send them.**
    ///
    /// The fast path is switched on where datagrams are *received*, so one end
    /// may take them and the other not — a stage box feeding a mixer through a
    /// firewall that was opened in one direction, which is the ordinary way a
    /// firewall gets opened.
    ///
    /// The end with no socket of its own has nothing to watch for and must not
    /// give up on that account: it can never receive a datagram, so a window
    /// waiting for one would expire every time and take a working path down with
    /// it.
    #[tokio::test]
    async fn one_end_taking_datagrams_is_enough_to_send() {
        let mut answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");

        // Only the end that receives.
        answering.take_datagrams().await.expect("a socket");

        let name = dialling.add_midi_port(api::Direction::Output);
        let link = dialling.join(&answering);

        until("the offer to be heard", {
            let answering = &answering;
            let name = name.clone();
            move || answering.heard_as(&name).is_some()
        })
        .await;

        until("the link to say it is carrying over datagrams", || {
            dialling.fast(&link)
        })
        .await;

        // Long enough that a window watching for datagrams that cannot arrive
        // would have expired.
        tokio::time::sleep(crate::network::WINDOW + crate::network::BEAT * 4).await;

        assert!(
            dialling.fast(&link),
            "an end with no socket of its own gave up on a path that works"
        );

        // And it is still carrying, that way.
        let ours = dialling.offered_as(&name).expect("an offer");
        let far = answering.heard_as(&name).expect("what was heard");

        let mut tx = dialling.engine.write(ours).expect("somewhere to write");
        let mut rx = answering.engine.claim(far).expect("something to read");

        assert!(tx.send(&[0x90, 64, 100]));

        let mut got = Vec::new();

        until("the run to arrive", || {
            rx.drain(&mut |message| got.push(message.to_vec()));
            !got.is_empty()
        })
        .await;

        assert_eq!(got, [vec![0x90, 64, 100]]);
        drop(link);
    }

    /// **A block of audio crosses a socket and comes out as the samples that
    /// went in.**
    ///
    /// Read and written through the same seam the cycle meets: a tap on one end
    /// and a feed on the other, which is what the control plane builds and what
    /// the mixer never sees behind. The samples are converted explicitly at each
    /// end, so this also says the two machines agree about byte order — which is
    /// a promise a link has to keep and a pointer cast would not.
    #[tokio::test]
    async fn a_block_of_audio_crosses_a_socket() {
        let answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");

        // Both running the same graph, which is the condition audio crosses
        // under: there is no resampler on this path.
        answering.clocked_at(48_000, 64);
        dialling.clocked_at(48_000, 64);

        let name = answering.add_audio_port(api::Direction::Output);
        let link = dialling.join(&answering);

        until("the audio offer to be heard", {
            let dialling = &dialling;
            let name = name.clone();
            move || dialling.heard_as(&name).is_some()
        })
        .await;

        let ours = answering.offered_as(&name).expect("an offer");
        let far = dialling.heard_as(&name).expect("what was heard");

        // Built the way the wiring pass builds them, off what the stream was
        // opened for rather than off anything the test decides.
        let frames = answering.engine.frames_of(ours);
        assert_eq!(frames, 64, "an audio stream was opened for no block");

        let mut tap = crate::network::Tap::blocks(
            ours,
            answering.engine.write(ours).expect("somewhere to write"),
            frames,
        );

        let mut feed = crate::network::Feed::blocks(
            far,
            dialling.engine.claim(far).expect("something to read"),
            dialling.engine.frames_of(far),
        );

        let block = (0..64)
            .map(|at| (at as f32 / 64.0) - 0.5)
            .collect::<Vec<_>>();

        assert!(tap.send_block(&block));

        let mut got = None;

        until("the block to arrive", || {
            got = feed.block().map(<[f32]>::to_vec);
            got.is_some()
        })
        .await;

        assert_eq!(got.as_deref(), Some(&block[..]));
        drop(link);
    }

    /// **A machine running at another rate draws no port for the audio**, which
    /// is the refusal end to end: silent, wrong, or absent, and absent is the
    /// one somebody can act on.
    ///
    /// Its MIDI ports still cross, which is what says this is a refusal of the
    /// offer rather than of the machine: a sequence has no rate, so there is
    /// nothing for it to disagree about.
    #[tokio::test]
    async fn an_offer_at_another_rate_draws_no_port() {
        let answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");

        answering.clocked_at(48_000, 64);
        dialling.clocked_at(44_100, 64);

        let audio = answering.add_audio_port(api::Direction::Output);
        let midi = answering.add_midi_port(api::Direction::Output);

        let link = dialling.join(&answering);

        // The sequence crosses, which is also what says the offer arrived at
        // all — otherwise this would pass on a link that never spoke.
        until("the MIDI offer to be heard", {
            let dialling = &dialling;
            let midi = midi.clone();
            move || dialling.heard_as(&midi).is_some()
        })
        .await;

        assert!(
            dialling.heard_as(&audio).is_none(),
            "a port was drawn for audio this desk cannot play"
        );

        drop(link);
    }

    /// **How long a run takes to cross, said out loud.**
    ///
    /// Not a threshold anybody should tune against — a build machine is a busy
    /// machine — but a number that appears in the output, so that a change which
    /// makes this path slower is visible to whoever made it rather than
    /// discovered on a stage.
    ///
    /// The bound is deliberately loose and deliberately *there*: anything past
    /// it is not jitter, it is a mechanism.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_run_crosses_quickly() {
        let answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");

        let name = answering.add_midi_port(api::Direction::Output);
        let link = dialling.join(&answering);

        until("the offer to be heard", {
            let dialling = &dialling;
            let name = name.clone();
            move || dialling.heard_as(&name).is_some()
        })
        .await;

        let ours = answering.offered_as(&name).expect("an offer");
        let far = dialling.heard_as(&name).expect("what was heard");

        let mut tx = answering.engine.write(ours).expect("somewhere to write");
        let mut rx = dialling.engine.claim(far).expect("something to read");

        let crossing = super::crossing(&answering.engine, &mut tx, &mut rx, 50).await;
        eprintln!("over the control socket: {crossing}");

        assert!(
            crossing.worst < std::time::Duration::from_millis(50),
            "a run took {:?} to cross, which is a mechanism rather than jitter",
            crossing.worst
        );

        drop(link);
    }

    /// **And how long one takes on a desk that is not nearly empty.**
    ///
    /// Every other measurement here is one port on one link, which is the one
    /// shape this path is certainly quick on. What a link actually does per
    /// wakeup is walk *every* stream leaving this machine and skip the ones
    /// that are not its own — so the cost of a run is a function of how much
    /// else is standing, and a desk with a stage's worth of ports on it is the
    /// case that would show it.
    ///
    /// Measured rather than restructured. The walk is a compare per stream on a
    /// map that is small by construction, and rewriting it to index by link
    /// before knowing whether it costs anything would be an optimisation
    /// defended against no evidence. This is the evidence, and it is cheap to
    /// keep: if the number here ever pulls away from the one above, the walk is
    /// what to look at first.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_loaded_desk_crosses_a_run_just_as_quickly() {
        let answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");

        // A stage's worth, and then the one this actually measures. They all
        // leave by the same link and every one of them is walked per wakeup.
        let mut names = Vec::new();

        for _ in 0..64 {
            names.push(answering.add_midi_port(api::Direction::Output));
        }

        let name = answering.add_midi_port(api::Direction::Output);
        let link = dialling.join(&answering);

        // The last one, so that everything before it is standing too: an offer
        // is one statement, and the one named last is heard last.
        until("every offer to be heard", {
            let dialling = &dialling;
            let name = name.clone();
            move || dialling.heard_as(&name).is_some()
        })
        .await;

        for name in &names {
            assert!(
                dialling.heard_as(name).is_some(),
                "a desk with sixty-five ports drew only some of them"
            );
        }

        let ours = answering.offered_as(&name).expect("an offer");
        let far = dialling.heard_as(&name).expect("what was heard");

        let mut tx = answering.engine.write(ours).expect("somewhere to write");
        let mut rx = dialling.engine.claim(far).expect("something to read");

        let crossing = super::crossing(&answering.engine, &mut tx, &mut rx, 50).await;
        eprintln!("over the control socket, with 65 ports: {crossing}");

        assert!(
            crossing.worst < std::time::Duration::from_millis(50),
            "a run took {:?} to cross a loaded desk, which is a mechanism rather than jitter",
            crossing.worst
        );

        drop(link);
    }

    /// **And how long one takes over datagrams**, which is the path whose whole
    /// reason for existing is that it is quicker.
    ///
    /// If this is not meaningfully faster than the control socket then the fast
    /// path is buying nothing: what it avoids is a lost packet stalling
    /// everything behind it, and if a poll is added on top of that then the poll
    /// is what a desk is waiting on either way.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_run_crosses_datagrams_quickly() {
        let mut answering = super::Machine::start().await.expect("a machine");
        let mut dialling = super::Machine::start().await.expect("a machine");

        answering.take_datagrams().await.expect("a socket");
        dialling.take_datagrams().await.expect("a socket");

        let name = answering.add_midi_port(api::Direction::Output);
        let link = dialling.join(&answering);

        until("the offer to be heard", {
            let dialling = &dialling;
            let name = name.clone();
            move || dialling.heard_as(&name).is_some()
        })
        .await;

        until("the link to carry over datagrams", || dialling.fast(&link)).await;

        let ours = answering.offered_as(&name).expect("an offer");
        let far = dialling.heard_as(&name).expect("what was heard");

        let mut tx = answering.engine.write(ours).expect("somewhere to write");
        let mut rx = dialling.engine.claim(far).expect("something to read");

        let crossing = super::crossing(&answering.engine, &mut tx, &mut rx, 50).await;
        eprintln!("over datagrams: {crossing}");

        assert!(
            crossing.worst < std::time::Duration::from_millis(50),
            "a datagram took {:?} to cross",
            crossing.worst
        );

        drop(link);
    }

    /// **And the same measured the other way round.**
    ///
    /// The two ends of a websocket are not the same shape underneath — one
    /// dialled and one answered — and only one of the two sockets is livemix's
    /// to configure. So the direction that leaves the *dialling* end is measured
    /// separately, because a delay that lived only there would be invisible to
    /// the measurement above and audible on a stage.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_run_crosses_quickly_from_the_dialling_end() {
        let answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");

        let name = dialling.add_midi_port(api::Direction::Output);
        let link = dialling.join(&answering);

        until("the offer to be heard", {
            let answering = &answering;
            let name = name.clone();
            move || answering.heard_as(&name).is_some()
        })
        .await;

        let ours = dialling.offered_as(&name).expect("an offer");
        let far = answering.heard_as(&name).expect("what was heard");

        let mut tx = dialling.engine.write(ours).expect("somewhere to write");
        let mut rx = answering.engine.claim(far).expect("something to read");

        let crossing = super::crossing(&dialling.engine, &mut tx, &mut rx, 50).await;
        eprintln!("out of the dialling end: {crossing}");

        assert!(
            crossing.worst < std::time::Duration::from_millis(50),
            "a run took {:?} to leave the dialling end",
            crossing.worst
        );

        drop(link);
    }

    /// **A machine running a different block size draws no port for the audio
    /// either.**
    ///
    /// The rate is not the only thing two ends have to agree about. A block is
    /// what a cycle plays, and a feed hands one over per cycle — so a far end
    /// producing blocks of a different length is one whose blocks arrive at the
    /// wrong rate *and* are the wrong length when they do: too few samples is a
    /// gap and too many is audio nobody plays.
    ///
    /// Refused for the same reason a rate mismatch is, and it is the same
    /// refusal: a port that is not drawn, rather than one that is drawn and
    /// sounds wrong.
    #[tokio::test]
    async fn an_offer_at_another_block_size_draws_no_port() {
        let answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");

        // The same rate, and not the same quantum — which is an ordinary way for
        // two graphs to be set up, since a quantum is per-graph.
        answering.clocked_at(48_000, 128);
        dialling.clocked_at(48_000, 64);

        let audio = answering.add_audio_port(api::Direction::Output);
        let midi = answering.add_midi_port(api::Direction::Output);

        let link = dialling.join(&answering);

        until("the MIDI offer to be heard", {
            let dialling = &dialling;
            let midi = midi.clone();
            move || dialling.heard_as(&midi).is_some()
        })
        .await;

        assert!(
            dialling.heard_as(&audio).is_none(),
            "a port was drawn for blocks this desk cannot play"
        );

        drop(link);
    }

    /// **A link made before the graph started still offers its audio.**
    ///
    /// The ordinary order of events on a machine that starts up: the server
    /// listens, links come up, and the audio backend connects a moment later.
    /// Until it does there is no rate, so there is nothing to offer audio at —
    /// and nothing announces a clock, which is deliberate for a browser
    /// (`web::serve` polls and compares once a second, because a reading that is
    /// a moment late has lost nothing).
    ///
    /// A link is not a reading. What a stale clock costs there is audio offered
    /// at a rate the desk is no longer running, or never offered at all — so it
    /// compares too, which is two atomic loads on a clock it is already waking
    /// on.
    #[tokio::test]
    async fn a_link_offers_audio_once_the_graph_has_started() {
        let answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");

        // A port on a desk whose graph has not said anything yet.
        let audio = answering.add_audio_port(api::Direction::Output);
        let midi = answering.add_midi_port(api::Direction::Output);

        let link = dialling.join(&answering);

        until("the MIDI offer to be heard", {
            let dialling = &dialling;
            let midi = midi.clone();
            move || dialling.heard_as(&midi).is_some()
        })
        .await;

        // Nothing to offer it at yet, which is right: an offer made against a
        // guessed rate is one the far end refuses and then has to be told about
        // again.
        assert!(dialling.heard_as(&audio).is_none());

        // And then the graph starts, which is a thing that happens and which
        // nothing announces.
        answering.clocked_at(48_000, 64);
        dialling.clocked_at(48_000, 64);

        until("the audio offer to be heard once the graph has started", {
            let dialling = &dialling;
            let audio = audio.clone();
            move || dialling.heard_as(&audio).is_some()
        })
        .await;

        drop(link);
    }
}
