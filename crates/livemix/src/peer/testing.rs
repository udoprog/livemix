//! Two mixers, in one process, joined by a real socket.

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
const PATIENCE: Duration = Duration::from_secs(5);

/// One livemix, as much of it as a link needs.
pub(crate) struct Machine {
    pub(crate) shared: Shared,
    pub(crate) engine: Arc<Engine>,
    pub(crate) address: SocketAddr,
    pub(crate) key: String,
    datagrams: Option<AbortOnDrop>,
    offer: tokio::sync::watch::Sender<Option<u16>>,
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
    pub(crate) async fn start() -> Result<Machine> {
        let config = crate::config::Config::new();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .context("standing up shared state")?;

        shared.shared().ensure_peer_key();

        let key = shared
            .shared()
            .peer_config()
            .key
            .context("a machine with no key")?;

        let engine = Arc::new(Engine::default());
        let (closing, closed) = tokio::sync::watch::channel(false);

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
    pub(crate) fn stop(&mut self) {
        self.server = None;
    }

    /// Put it back, on the address it had.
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
    pub(crate) fn add_midi_port(&self, direction: api::Direction) -> String {
        let state = self.shared.shared();
        state.add_port(direction, api::Kind::None, true);

        let ports = state.ports().lock();

        ports
            .values()
            .filter(|port| port.direction == direction)
            .max_by_key(|port| port.order)
            .map(|port| port.name.clone())
            .expect("a port that was just added")
    }

    /// Take a port off this desk again, by the name it was added under.
    pub(crate) fn remove_port(&self, name: &str) {
        let state = self.shared.shared();

        let id = {
            let ports = state.ports().lock();

            ports
                .values()
                .find(|port| port.name == name)
                .map(|port| port.id)
                .expect("a port that is on this desk")
        };

        state.remove_port(id);
    }

    /// Which stream one of *this* machine's own ports is offered on, by name.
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
    pub(crate) fn clocked_at(&self, rate: u32, frames: u32) {
        let state = self.shared.shared();
        state.set_graph_rate(rate);
        state.set_graph_quantum(frames);
    }

    /// Put an audio port on this desk, and answer what it is called.
    pub(crate) fn add_audio_port(&self, direction: api::Direction) -> String {
        let state = self.shared.shared();
        state.add_port(direction, api::Kind::Mono, false);

        let ports = state.ports().lock();

        ports
            .values()
            .filter(|port| port.direction == direction)
            .max_by_key(|port| port.order)
            .map(|port| port.name.clone())
            .expect("a port that was just added")
    }

    /// Take datagrams on a port the operating system picked, and answer which.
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
    pub(crate) fn say_datagrams(&self, port: Option<u16>) {
        let state = self.shared.shared();
        let mut config = state.peer_config();
        config.datagrams = port;

        if let Some(payload) = config.encode() {
            state.set_config(api::PeerConfig::KEY, payload);
        }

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

    /// Put a controller on this desk and share it, answering the control
    /// port it is heard on — which is what the far end takes up and what every
    /// mapping over there names.
    pub(crate) fn share_controller(&self, name: &str) -> api::ControllerId {
        use crate::shared::midi_testing;

        let state = self.shared.shared();
        let (id, _, _) = midi_testing::controller(&state, api::MidiProtocol::Raw);

        midi_testing::name(&state, id, name);
        midi_testing::share(&state, id);
        id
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

    /// Take up a controller another machine is sharing, and answer the control
    /// port this desk will hear it on.
    pub(crate) fn take_up(&self, device: &api::SharedDevice) -> api::ControllerId {
        let local = crate::shared::midi_testing::own(
            &self.shared.shared(),
            api::MidiProtocol::Raw,
            None,
            None,
        );

        let payload = api::Subscription {
            local,
            driving: false,
        }
        .encode()
        .expect("a subscription encodes");

        self.shared.shared().set_config(
            api::Subscription::key(device.machine, device.controller),
            payload,
        );

        local
    }

    /// Ask to drive one this desk has taken up.
    pub(crate) fn drive(&self, device: &api::SharedDevice, local: api::ControllerId) {
        let payload = api::Subscription {
            local,
            driving: true,
        }
        .encode()
        .expect("a subscription encodes");

        self.shared.shared().set_config(
            api::Subscription::key(device.machine, device.controller),
            payload,
        );
    }

    /// What this machine is, as the machines it is joined to know it.
    pub(crate) fn machine(&self) -> Option<api::MachineId> {
        self.shared.shared().peer_config().machine
    }

    /// Dial `far` from this machine, and keep the link up until the answer is
    /// dropped.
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
    pub(crate) id: api::PeerId,
    task: JoinHandle<()>,
}

impl Drop for Link {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// How long one run takes to cross, over many runs.
pub(crate) struct Crossing {
    pub(crate) worst: Duration,
    pub(crate) total: Duration,
    pub(crate) runs: u32,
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
pub(crate) async fn until(what: &str, mut f: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + PATIENCE;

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
pub(crate) struct Joined {
    pub(crate) dialling: Machine,
    pub(crate) answering: Machine,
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
    use std::time::Duration;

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

        assert!(joined.dialling.machine().is_some());
        assert!(joined.answering.machine().is_some());
        assert_ne!(joined.dialling.machine(), joined.answering.machine());
    }

    /// **A run put in one end comes out the other, over a socket.** The
    /// conversation rather than the pieces: the pieces are covered, and what
    /// this says is that they happen in an order that works — which is the only
    /// thing a socket adds and the only thing a direct call cannot get wrong.
    #[tokio::test]
    async fn a_run_crosses_a_real_socket() {
        let joined = Joined::start().await.expect("two machines");

        let name = joined.dialling.add_midi_port(api::Direction::Output);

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
    #[tokio::test]
    async fn the_first_restatement_is_heard() {
        let answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");

        let name = answering.add_midi_port(api::Direction::Output);

        let link = dialling.join(&answering);

        let heard = {
            let dialling = &dialling;
            let name = name.clone();
            move || dialling.heard_as(&name).is_some()
        };

        until("the first restatement to be heard", heard).await;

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

        let ours = answering.offered_as(&name).expect("an offer");
        let mut tx = answering.engine.write(ours).expect("somewhere to write");

        answering.stop();

        until("the link to report it is down", || {
            dialling.state_of(&link) == Some(api::PeerState::Down)
        })
        .await;

        assert!(tx.send(&[0x90, 60, 100]));

        answering
            .start_again()
            .await
            .expect("the machine comes back");

        until("the link to come back on its own", || {
            dialling.state_of(&link) == Some(api::PeerState::Connected)
        })
        .await;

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

        let mut rx = dialling.engine.claim(after).expect("something to read");
        let mut got = Vec::new();
        rx.drain(&mut |message| got.push(message.to_vec()));

        assert!(got.is_empty(), "a chord from before the outage arrived");

        drop(link);
    }

    /// **A run put in after the far end came back comes out the other side.**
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
    #[tokio::test]
    async fn a_socket_that_has_gone_takes_its_box_with_it() {
        let answering = super::Machine::start().await.expect("a machine");
        let mut dialling = super::Machine::start().await.expect("a machine");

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

        dialling.stop();
        drop(link);

        until("the answering end to take the box down", {
            let answering = &answering;
            let name = name.clone();
            move || !drawn(answering, name.clone())
        })
        .await;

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

    /// **A controller on one machine moves a fader on another, over a socket.**
    #[tokio::test]
    async fn a_controller_on_another_machine_moves_a_fader() {
        let joined = Joined::start().await.expect("two machines");

        let device = joined.answering.share_controller("Keys");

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

        let state = joined.dialling.shared.shared();
        state.add_port(api::Direction::Input, api::Kind::Mono, false);
        let port = *state.ports().lock().keys().next().expect("a port");

        let control = api::ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        };

        state.arm_midi_learn(control, None);

        let turn = |value: u8| {
            joined.answering.shared.shared().on_controller_message(
                device,
                api::MidiProtocol::Raw,
                &[0xb0, 7, value],
            );
        };

        until("the mapping to be learned", || {
            turn(64);
            !state.midi_mappings().is_empty()
        })
        .await;

        let mappings = state.midi_mappings();
        assert_eq!(mappings.len(), 1);

        assert_eq!(mappings[0].1.controller, local);

        state.apply_control(control, 500);
        assert_eq!(
            state.ports().lock()[&port].state.gain,
            api::fader::to_gain(500, api::fader::FADER_STEPS)
        );

        until("the fader to follow the controller", || {
            turn(127);
            turn(0);
            state.ports().lock()[&port].state.gain == 0.0
        })
        .await;
    }

    /// **Exactly one machine drives a shared controller, and both are told the
    /// same answer.**
    #[tokio::test]
    async fn one_machine_drives_a_shared_controller() {
        let answering = super::Machine::start().await.expect("a machine");
        let one = super::Machine::start().await.expect("a machine");
        let two = super::Machine::start().await.expect("a machine");

        let device = answering.share_controller("Keys");

        let first = one.join(&answering);
        let second = two.join(&answering);

        let heard = |machine: &super::Machine| machine.shared_device("Keys").is_some();

        until("both to hear the share", || heard(&one) && heard(&two)).await;

        let shared_one = one.shared_device("Keys").expect("a shared device");
        let shared_two = two.shared_device("Keys").expect("a shared device");

        let local_one = one.take_up(&shared_one);
        let local_two = two.take_up(&shared_two);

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
    #[tokio::test]
    async fn only_the_holder_can_tell_a_shared_controller_anything() {
        let joined = Joined::start().await.expect("two machines");

        let device = joined.answering.share_controller("Keys");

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

        let state = joined.dialling.shared.shared();

        until("nothing to be passed on without the claim", || {
            state.tell_shared(local, &[0xb0, 7, 64]);

            let mut waiting = Vec::new();
            joined.answering.shared.shared().take_told(&mut waiting);
            waiting.is_empty()
        })
        .await;

        joined.dialling.drive(&shared, local);

        until("the claim to be granted", || {
            joined.answering.shared.shared().driver_of(device) == joined.dialling.machine()
        })
        .await;

        let mut told = Vec::new();

        until("the controller to be told where its fader is", || {
            state.tell_shared(local, &[0xb0, 7, 64]);
            joined.answering.shared.shared().take_told(&mut told);
            !told.is_empty()
        })
        .await;

        assert_eq!(told[0].0, device);
        assert_eq!(told[0].1, vec![0xb0, 7, 64]);
    }

    /// **A run crosses over datagrams once both ends take them.**
    #[tokio::test]
    async fn a_run_crosses_over_datagrams() {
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
    #[tokio::test]
    async fn a_datagram_port_moves_under_a_live_link_that_answered() {
        let mut answering = super::Machine::start().await.expect("a machine");
        let mut dialling = super::Machine::start().await.expect("a machine");

        let first = answering.take_datagrams().await.expect("a socket");
        dialling.take_datagrams().await.expect("a socket");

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

        let moved_at = tokio::time::Instant::now();
        let second = dialling.take_datagrams().await.expect("another socket");

        assert_ne!(first, second, "the port did not actually move");

        got.clear();

        until("a run to arrive over the moved port", || {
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

        assert!(
            dialling.fast(&link),
            "the link stopped carrying over datagrams"
        );

        drop(link);
    }

    /// **A link that is losing signal says so on the face of the peer.**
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

        assert!(
            !dialling.faults_of(&link).any(),
            "a link that had lost nothing reported a fault"
        );

        let far = dialling.heard_as(&name).expect("what was heard");

        dialling.engine.carried(
            far.link,
            &peer::Frame {
                stream: far.stream,
                mine: true,
                seq: 5,
                messages: &[3, 0, 0x90, 60, 100],
            },
        );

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

        assert_eq!(
            dialling.state_of(&link),
            Some(api::PeerState::Connected),
            "losing a run took the link down"
        );

        assert_eq!(
            dialling.faults_of(&link).lost,
            4,
            "the count was drained by being read"
        );
    }

    /// **A link that is offered a port nothing is listening on goes back to the
    /// control socket, and says so.**
    #[tokio::test]
    async fn a_fast_path_that_does_not_work_is_given_up_on() {
        let answering = super::Machine::start().await.expect("a machine");
        let mut dialling = super::Machine::start().await.expect("a machine");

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

        until("the link to try the fast path", || dialling.fast(&link)).await;

        until("the link to give up on the fast path", || {
            !dialling.fast(&link)
        })
        .await;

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
    #[tokio::test]
    async fn one_end_taking_datagrams_is_enough_to_send() {
        let mut answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");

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

        tokio::time::sleep(crate::network::WINDOW + crate::network::BEAT * 4).await;

        assert!(
            dialling.fast(&link),
            "an end with no socket of its own gave up on a path that works"
        );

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
    #[tokio::test]
    async fn a_block_of_audio_crosses_a_socket() {
        let answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");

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
    #[tokio::test]
    async fn an_offer_at_another_rate_draws_no_port() {
        let answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");

        answering.clocked_at(48_000, 64);
        dialling.clocked_at(44_100, 64);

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
            "a port was drawn for audio this desk cannot play"
        );

        drop(link);
    }

    /// **How long a run takes to cross, said out loud.**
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

    /// **How long the far end takes to hear that a port is gone.**
    ///
    /// A desk holding a peer's notes finishes them when the feed stops, and the
    /// feed stops when the offer is withdrawn: `refresh_connections` reads
    /// `fed` off `self.feeds`, which clears `connected.events`, which clears
    /// `carries.events`, which is what a release reads as no longer carrying --
    /// `deliver_direct_events` for a port routed straight to an output,
    /// `Bus::process` for one routed through a bus. So nothing at the far end
    /// can begin until the withdrawal has crossed, and this is that wait. A
    /// port dying is not a link dying: the link stays up and the socket is
    /// idle, so the only thing between the two desks is one restatement.
    ///
    /// What follows the crossing is not timed here and is bounded rather than
    /// measured: the backend blocks in `poll` and is woken by the shared-state
    /// notify rather than by any timer, so the reconcile is a wakeup and not an
    /// interval, and the release is published by the next cycle after it --
    /// `mixed_channel_carries_follows_connections_and_releases_a_disconnected_keyboard`
    /// in `mixer::tests` is that cycle, asserted on the connection going away.
    /// One quantum, then, and not the fifty milliseconds a file-polling
    /// observation once suggested.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_removed_port_stops_being_heard_quickly() {
        const RUNS: u32 = 20;

        let answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");
        let link = dialling.join(&answering);

        let mut worst = Duration::ZERO;
        let mut total = Duration::ZERO;
        let mut first = Duration::ZERO;

        for at in 0..RUNS {
            let name = answering.add_midi_port(api::Direction::Output);

            until("the offer to be heard", {
                let dialling = &dialling;
                let name = name.clone();
                move || dialling.heard_as(&name).is_some()
            })
            .await;

            let removed = tokio::time::Instant::now();
            answering.remove_port(&name);

            until("the offer to be withdrawn", {
                let dialling = &dialling;
                let name = name.clone();
                move || dialling.heard_as(&name).is_none()
            })
            .await;

            let took = removed.elapsed();

            if at == 0 {
                first = took;
                continue;
            }

            worst = worst.max(took);
            total += took;
        }

        let withdrawing = super::Crossing {
            worst,
            total,
            runs: RUNS.saturating_sub(1),
            first,
        };

        eprintln!("a withdrawn offer, over the control socket: {withdrawing}");

        assert!(
            withdrawing.worst < std::time::Duration::from_millis(50),
            "a withdrawal took {:?} to cross, which is a mechanism rather than jitter",
            withdrawing.worst
        );

        drop(link);
    }

    /// **And how long one takes on a desk that is not nearly empty.**
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_loaded_desk_crosses_a_run_just_as_quickly() {
        let answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");

        let mut names = Vec::new();

        for _ in 0..64 {
            names.push(answering.add_midi_port(api::Direction::Output));
        }

        let name = answering.add_midi_port(api::Direction::Output);
        let link = dialling.join(&answering);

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
    #[tokio::test]
    async fn an_offer_at_another_block_size_draws_no_port() {
        let answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");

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
    #[tokio::test]
    async fn a_link_offers_audio_once_the_graph_has_started() {
        let answering = super::Machine::start().await.expect("a machine");
        let dialling = super::Machine::start().await.expect("a machine");

        let audio = answering.add_audio_port(api::Direction::Output);
        let midi = answering.add_midi_port(api::Direction::Output);

        let link = dialling.join(&answering);

        until("the MIDI offer to be heard", {
            let dialling = &dialling;
            let midi = midi.clone();
            move || dialling.heard_as(&midi).is_some()
        })
        .await;

        assert!(dialling.heard_as(&audio).is_none());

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
