//! The socket datagrams arrive on, and the one they leave from.
//!
//! # Bound where they are *received*
//!
//! One socket per machine, bound because somebody stored a port (see
//! `api::PeerConfig::datagrams`). That is deliberate and it is the whole shape
//! of this mode: the receiving end is the one that has to bind and the one whose
//! firewall has to be opened, so it is the one that decides. A sender cannot
//! turn this on remotely.
//!
//! # What arrives is dropped unless it was let in
//!
//! A port on a network takes whatever is sent to it. Every datagram is checked
//! against the tokens issued over `/peer` — the socket that has already checked
//! a key — before a single field of it is acted on, and everything else is
//! dropped without being parsed. See [`super::datagram`].
//!
//! # Nothing here is ever answered
//!
//! Not acknowledged, not retried, not asked about. A datagram that is lost is a
//! block that is lost, which the sequence tells the far end about and which it
//! counts. The moment one could cause a retransmit it would have the latency of
//! the socket it was meant to avoid.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Result;
use tokio::net::UdpSocket;

use super::Engine;
use super::datagram::{Datagram, MAX};

/// Bind the socket this machine takes datagrams on.
///
/// Answers `None` where nothing is stored, which is the ordinary case: this mode
/// is off until somebody turns it on, and a machine with no socket bound is one
/// every link falls back to the control socket for.
///
/// A port that cannot be bound is reported and is **not** fatal. livemix carries
/// signal without this, so a mixer that would not start because a second socket
/// was in use would be a mixer refusing to run for the sake of an optimisation.
pub(crate) async fn bind(host: Option<&str>, port: Option<u16>) -> Option<Arc<UdpSocket>> {
    let port = port?;

    // Unspecified unless somebody pinned an interface, which is what it always
    // was: a peer reaches this machine at whatever address it already dialled,
    // and pinning one would refuse the others for no reason this end knows.
    //
    // Somewhere to say otherwise, because a desk on a stage LAN and a house wifi
    // both may mean to take signal on only one of them.
    //
    // **Resolved rather than parsed.** What is stored is what somebody picked
    // out of the address menu, and that menu's first choice is `localhost`,
    // which is a name and not a number: `"localhost:8141".parse::<SocketAddr>()`
    // fails, so parsing would have quietly refused the one address every machine
    // certainly has. Handing the pair to `bind` lets it resolve, which is what
    // the web server does with the same stored form.
    match host {
        Some(host) => match UdpSocket::bind((host, port)).await {
            Ok(socket) => {
                tracing::info!(%host, port, "Taking datagrams");
                Some(Arc::new(socket))
            }
            // **Not taken at all, rather than taken everywhere.** An address is
            // pinned to keep signal *off* a network — a stage LAN beside a house
            // wifi — so falling back to every interface would do the opposite of
            // what the setting was set for, and do it silently. Losing the fast
            // path is the smaller harm: links go back to the control socket,
            // which is what they do wherever datagrams are off.
            Err(error) => {
                tracing::warn!(
                    %host,
                    port,
                    ?error,
                    "Could not take datagrams on the address stored for them; links will use the control socket"
                );
                None
            }
        },
        None => {
            // Both families, which is what the unspecified address means here.
            let address = SocketAddr::from(([0, 0, 0, 0], port));

            match UdpSocket::bind(address).await {
                Ok(socket) => {
                    tracing::info!(%address, "Taking datagrams");
                    Some(Arc::new(socket))
                }
                Err(error) => {
                    tracing::warn!(%address, ?error, "Could not take datagrams; links will use the control socket");
                    None
                }
            }
        }
    }
}

/// Read datagrams until the socket goes away.
///
/// One task for the machine rather than one per link, because there is one
/// socket: which link a datagram belongs to is what its token says, and asking
/// that is cheaper than binding a port per conversation and telling every far end
/// which of them to use.
pub(crate) async fn receive(socket: Arc<UdpSocket>, engine: Arc<Engine>) -> Result<()> {
    // Sized to the largest datagram this build sends. A longer one is somebody
    // else's, and truncating it is what `recv_from` does — which is fine,
    // because a truncated datagram is one that will not read as ours.
    let mut buffer = vec![0u8; MAX];

    loop {
        let (len, from) = match socket.recv_from(&mut buffer).await {
            Ok(read) => read,
            // A datagram socket reports the *previous* send's failure on the
            // next receive on some platforms, so an error here is not this
            // read's and is not a reason to stop taking signal.
            Err(error) if recoverable(&error) => continue,
            Err(error) => return Err(error.into()),
        };

        let Some(datagram) = Datagram::read(&buffer[..len]) else {
            // Not ours, or not this build's. Dropped without being parsed and
            // without being logged: a port on a network is sent all sorts of
            // things, and a line per one of them is a log nobody can read.
            continue;
        };

        let Some(link) = engine.link_of(datagram.token) else {
            // A token this machine never issued, or one from a conversation that
            // has ended. The same answer either way, and the same silence: it is
            // what the check is *for*.
            tracing::trace!(%from, "A datagram nobody was let in for");
            continue;
        };

        // Noted before anything else, including before a heartbeat is dropped
        // and before a run is delivered: what it says is that this path works,
        // which is true of a datagram carrying nothing as much as of one
        // carrying a chord. See `Engine::datagram_seen`.
        engine.datagram_seen(link);

        if datagram.seq == 0 {
            // A heartbeat, which carries nothing and is not a run: a sequence
            // counts from one, so this is a number no run ever has. See
            // `Sending::beat`.
            continue;
        }

        // From here it is a run like any other, and nothing below can tell which
        // socket it arrived on — which is the point of both modes carrying the
        // same thing. See `Engine::carried`.
        engine.carried(
            link,
            &peer::Frame {
                stream: datagram.stream,
                mine: datagram.mine,
                seq: datagram.seq,
                messages: datagram.messages,
            },
        );
    }
}

/// Whether an error on a datagram socket is one to carry on past.
///
/// **Nearly all of them are.** A datagram socket has no connection to lose:
/// what is reported here is usually the previous *send* failing — an
/// unreachable host, a router saying no — and stopping the reader for that would
/// be one machine going away taking the whole fast path with it.
fn recoverable(error: &io::Error) -> bool {
    !matches!(
        error.kind(),
        io::ErrorKind::NotConnected | io::ErrorKind::BrokenPipe
    )
}

/// How often a link that has said nothing says nothing out loud.
///
/// Slow enough to cost nothing on a desk with several links, and fast enough
/// that a path which does not work is noticed inside [`WINDOW`] while somebody
/// is still setting the machine up.
pub(crate) const BEAT: std::time::Duration = std::time::Duration::from_millis(250);

/// How long a link goes without a datagram before it gives up on this path.
///
/// Several heartbeats, so that a burst of loss is not a fallback: what this is
/// for is a path that does not work at all — a firewall, a rule nobody opened —
/// and not a network having a bad moment, which is what this mode is *for*
/// tolerating.
pub(crate) const WINDOW: std::time::Duration = std::time::Duration::from_secs(2);

/// Where one link's datagrams go, and the socket they go from.
///
/// **Per link rather than per machine**, unlike the socket they arrive on: what
/// a sender needs is somewhere to send from, and a socket of its own is a few
/// bytes of kernel state against having to share one across tasks that come and
/// go with their links.
pub(crate) struct Sending {
    socket: UdpSocket,
    to: SocketAddr,
    /// What the far end issued for this link; see `super::datagram`.
    token: u64,
    /// Where a datagram is written before it goes, reused across sends.
    out: Vec<u8>,
}

impl Sending {
    /// Open the way to one far end, or `None` where there is none to open.
    ///
    /// The host comes from the address this link was made with rather than from
    /// anything the far end said about itself: an address a machine states about
    /// *itself* is the one thing on a network most likely to be wrong.
    pub(crate) async fn open(host: &str, fast: peer::Fast) -> Option<Sending> {
        let port = fast.port?;
        let to = tokio::net::lookup_host((host, port)).await.ok()?.next()?;

        // Any port, because nothing ever answers a datagram: what this socket is
        // for is one direction, and the far end never sends to it.
        let socket = UdpSocket::bind(SocketAddr::from(([0, 0, 0, 0], 0)))
            .await
            .ok()?;

        Some(Sending {
            socket,
            to,
            token: fast.token,
            out: Vec::new(),
        })
    }

    /// Say nothing, so that the far end knows this path is working.
    ///
    /// **Because nothing on it is ever answered.** A sender cannot tell a
    /// datagram that arrived from one a firewall ate; only the receiver knows,
    /// and on a quiet link there is nothing for it to know *from*. So a link
    /// that has said nothing lately says nothing out loud, on a clock slow
    /// enough to cost nothing and fast enough that a fallback is noticed while
    /// somebody is still setting the desk up.
    pub(crate) async fn beat(&mut self) {
        let datagram = Datagram {
            token: self.token,
            stream: peer::StreamId::new(0),
            mine: true,
            // Zero, which is a number no run ever has: a sequence counts from
            // one, so this cannot be read as a run that was lost.
            seq: 0,
            cycle: 0,
            messages: &[],
        };

        if datagram.write(&mut self.out) {
            let _ = self.socket.send_to(&self.out, self.to).await;
        }
    }

    /// Put one run on the wire, and answer whether it went.
    ///
    /// **Nothing is retried and nothing is waited for.** A send that fails is a
    /// block that is lost, which is what this path is: the far end's sequence
    /// notices, and the alternative — trying again — is the latency this mode
    /// was chosen to avoid.
    ///
    /// A run too long for one datagram answers `false` and is **not** lost: the
    /// caller sends it the reliable way instead. Fragmenting it is refused for
    /// the reason [`MAX`] gives — a fragmented datagram is lost whenever any
    /// fragment is — and dropping it would make a block of audio at a large
    /// quantum something this mode silently could not carry.
    pub(crate) async fn send(&mut self, run: &super::engine::Outgoing) -> bool {
        let datagram = Datagram {
            token: self.token,
            stream: run.stream,
            mine: run.mine,
            seq: run.seq,
            // Not a time and not a clock to be corrected against; see
            // `Datagram::cycle`. The run number stands in until a block has a
            // frame stamp to carry, which is the audio item.
            cycle: run.seq,
            messages: &run.messages[..],
        };

        if !datagram.write(&mut self.out) {
            // Too long for one datagram, so it takes the reliable path: the
            // caller reads this answer as "not sent" and sends it as a frame.
            tracing::trace!(len = run.messages.len(), "A run too long for a datagram");
            return false;
        }

        self.socket.send_to(&self.out, self.to).await.is_ok()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::datagram::Datagram;
    use super::{Engine, bind, receive};

    /// **What was let in arrives, and what was not is dropped.** The whole of
    /// what the socket decides, over a real one on the loopback — because the
    /// only way to be sure a datagram survives the crossing is to send one.
    ///
    /// Not an e2e test, deliberately: one that bound a port would fail on
    /// somebody's machine for a reason that has nothing to do with livemix. This
    /// binds a port the operating system picked, which is the version of that
    /// which cannot collide.
    /// **A pinned address is bound to, a name is resolved, and one this machine
    /// does not have takes no datagrams at all.**
    ///
    /// `localhost` is the case that would otherwise be missed. It is the first
    /// choice in the address menu and it is a *name*, so an implementation that
    /// parsed the stored text as a `SocketAddr` would refuse the one address
    /// every machine certainly has, while working perfectly on every numeric one
    /// anybody would think to try by hand.
    ///
    /// The last third is the design decision rather than a mechanism. An address
    /// is pinned to keep signal off a network, so an address that cannot be
    /// bound must not fall back to every interface: that is the opposite of what
    /// the setting was set for, done silently. Links go back to the control
    /// socket instead, which is what they do wherever datagrams are off.
    #[tokio::test]
    async fn a_pinned_address_is_bound_and_a_bad_one_takes_nothing() {
        let pinned = bind(Some("127.0.0.1"), Some(0))
            .await
            .expect("a socket on loopback");

        assert_eq!(
            pinned.local_addr().expect("an address").ip(),
            std::net::Ipv4Addr::LOCALHOST,
            "the stored interface is the one bound"
        );

        let named = bind(Some("localhost"), Some(0))
            .await
            .expect("a socket on a name rather than a number");

        assert!(
            named.local_addr().expect("an address").ip().is_loopback(),
            "the menu's own first choice is an address this can bind"
        );

        assert!(
            bind(Some("192.0.2.1"), Some(0)).await.is_none(),
            "an address this machine does not have takes no datagrams rather than taking them everywhere"
        );

        // And off is still off: an address without a port is not a machine that
        // takes datagrams, because the port is what says whether this is on.
        assert!(
            bind(Some("127.0.0.1"), None).await.is_none(),
            "a host alone does not turn datagrams on"
        );
    }

    #[tokio::test]
    async fn a_datagram_that_was_let_in_arrives() {
        let engine = Arc::new(Engine::default());
        let link = crate::network::LinkId::next();

        let stream = crate::network::Stream {
            link,
            offered: crate::network::Offered::There,
            stream: peer::StreamId::new(4),
        };

        let mut rx = engine.open_inbound(stream);

        let socket = bind(None, Some(0)).await.expect("a socket on any port");
        let address = socket.local_addr().expect("an address");

        let reader = tokio::spawn(receive(socket, engine.clone()));

        let sender = tokio::net::UdpSocket::bind("127.0.0.1:0")
            .await
            .expect("a sender");

        let mut out = Vec::new();

        let send = |token: u64, message: &[u8], out: &mut Vec<u8>| {
            let mut run = Vec::new();
            crate::peer::frame(&mut run, message);

            Datagram {
                token,
                stream: peer::StreamId::new(4),
                mine: true,
                seq: 1,
                cycle: 0,
                messages: &run[..],
            }
            .write(out);
        };

        // A token nobody issued, which is what a port on a network mostly gets.
        send(0xdead_beef, &[0x90, 60, 100], &mut out);
        sender.send_to(&out, address).await.expect("sent");

        // And one that was.
        let token = engine.authorise(link);
        send(token, &[0xb0, 7, 64], &mut out);
        sender.send_to(&out, address).await.expect("sent");

        // Read until the one that was let in shows up. Waiting on *that* rather
        // than on both is what makes this a test rather than a race: the two
        // were sent in order down one socket, so the first arriving after the
        // second would be the failure this asserts against.
        let mut got = Vec::new();

        for _ in 0..100 {
            rx.drain(&mut |message| got.push(message.to_vec()));

            if !got.is_empty() {
                break;
            }

            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }

        assert_eq!(
            got,
            [vec![0xb0, 7, 64]],
            "a datagram nobody was let in for arrived"
        );

        reader.abort();
    }
}
