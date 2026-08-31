//! The socket datagrams arrive on, and the one they leave from.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Result;
use tokio::net::UdpSocket;

use super::Engine;
use super::datagram::{Datagram, MAX};

/// Bind the socket this machine takes datagrams on.
pub(crate) async fn bind(host: Option<&str>, port: Option<u16>) -> Option<Arc<UdpSocket>> {
    let port = port?;

    match host {
        Some(host) => match UdpSocket::bind((host, port)).await {
            Ok(socket) => {
                tracing::info!(%host, port, "Taking datagrams");
                Some(Arc::new(socket))
            }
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
pub(crate) async fn receive(socket: Arc<UdpSocket>, engine: Arc<Engine>) -> Result<()> {
    let mut buffer = vec![0u8; MAX];

    loop {
        let (len, from) = match socket.recv_from(&mut buffer).await {
            Ok(read) => read,
            Err(error) if recoverable(&error) => continue,
            Err(error) => return Err(error.into()),
        };

        let Some(datagram) = Datagram::read(&buffer[..len]) else {
            continue;
        };

        let Some(link) = engine.link_of(datagram.token) else {
            tracing::trace!(%from, "A datagram nobody was let in for");
            continue;
        };

        engine.datagram_seen(link);

        if datagram.seq == 0 {
            continue;
        }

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
fn recoverable(error: &io::Error) -> bool {
    !matches!(
        error.kind(),
        io::ErrorKind::NotConnected | io::ErrorKind::BrokenPipe
    )
}

/// How often a link that has said nothing says nothing out loud.
pub(crate) const BEAT: std::time::Duration = std::time::Duration::from_millis(250);

/// How long a link goes without a datagram before it gives up on this path.
pub(crate) const WINDOW: std::time::Duration = std::time::Duration::from_secs(2);

/// Where one link's datagrams go, and the socket they go from.
pub(crate) struct Sending {
    socket: UdpSocket,
    to: SocketAddr,
    token: u64,
    out: Vec<u8>,
}

impl Sending {
    /// Open the way to one far end, or `None` where there is none to open.
    pub(crate) async fn open(host: &str, fast: peer::Fast) -> Option<Sending> {
        let port = fast.port?;
        let to = tokio::net::lookup_host((host, port)).await.ok()?.next()?;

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
    pub(crate) async fn beat(&mut self) {
        let datagram = Datagram {
            token: self.token,
            stream: peer::StreamId::new(0),
            mine: true,
            seq: 0,
            cycle: 0,
            messages: &[],
        };

        if datagram.write(&mut self.out) {
            let _ = self.socket.send_to(&self.out, self.to).await;
        }
    }

    /// Put one run on the wire, and answer whether it went.
    pub(crate) async fn send(&mut self, run: &super::engine::Outgoing) -> bool {
        let datagram = Datagram {
            token: self.token,
            stream: run.stream,
            mine: run.mine,
            seq: run.seq,
            cycle: run.seq,
            messages: &run.messages[..],
        };

        if !datagram.write(&mut self.out) {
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

        send(0xdead_beef, &[0x90, 60, 100], &mut out);
        sender.send_to(&out, address).await.expect("sent");

        let token = engine.authorise(link);
        send(token, &[0xb0, 7, 64], &mut out);
        sender.send_to(&out, address).await.expect("sent");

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
