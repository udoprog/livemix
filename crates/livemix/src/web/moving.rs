//! The listening socket, moved without disturbing anybody already connected.

use std::io;
use std::net::SocketAddr;
use std::time::Duration;

use axum::serve::Listener;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

/// Where the server is asked to listen, and where it actually is.
pub(crate) type Wanted = watch::Receiver<Option<api::Bind>>;

/// Where the server is listening, as the two facts a page needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Serving {
    pub(crate) address: String,
    pub(crate) bind: Option<api::Bind>,
}

/// The listener `axum::serve` is given, which is not the socket it started with.
pub(crate) struct Moving {
    inner: Option<TcpListener>,
    wanted: Wanted,
    serving: watch::Sender<Serving>,
}

impl Moving {
    /// Take over a socket that is already bound and listening.
    pub(crate) fn new(inner: TcpListener, wanted: Wanted, serving: watch::Sender<Serving>) -> Self {
        Self {
            inner: Some(inner),
            wanted,
            serving,
        }
    }

    /// Move to whatever is wanted now, or stay where it is if that cannot be
    /// done.
    async fn rebind(&mut self) -> bool {
        let Some(bind) = self.wanted.borrow_and_update().clone() else {
            return false;
        };

        let wanted = bind.to_string();

        if self.serving.borrow().bind.as_ref() == Some(&bind) {
            return false;
        }

        if crate::sandbox::is_confined() {
            let port = self
                .inner
                .as_ref()
                .and_then(|listener| listener.local_addr().ok())
                .map(|address| address.port());
            if !crate::sandbox::observed_bind_attempt(port, &bind) {
                crate::sandbox::escape(format!("asked to listen on {wanted}"));
            }
            return false;
        }

        let previous = match self.inner.as_ref().map(TcpListener::local_addr) {
            Some(Ok(address)) => address.to_string(),
            _ => {
                tracing::warn!("Could not read the address livemix is on; not moving it");
                return false;
            }
        };

        self.inner = None;

        let held = self.serving.borrow().bind.clone();

        match TcpListener::bind(&wanted).await {
            Ok(listener) => {
                self.replace(listener, &wanted, Some(bind));
                true
            }
            Err(error) => {
                tracing::warn!(
                    %wanted,
                    ?error,
                    "Could not listen on the stored address; staying where livemix is"
                );

                match TcpListener::bind(&previous).await {
                    Ok(listener) => self.replace(listener, &previous, held),
                    Err(error) => tracing::error!(
                        %previous,
                        ?error,
                        "Could not listen again on the address livemix was on"
                    ),
                }

                false
            }
        }
    }

    /// Serve from this socket from now on, and say where that is.
    fn replace(&mut self, listener: TcpListener, wanted: &str, bind: Option<api::Bind>) {
        let address = match listener.local_addr() {
            Ok(address) => address.to_string(),
            Err(_) => wanted.to_owned(),
        };

        tracing::info!("Listening on http://{address}");

        self.inner = Some(listener);
        let _ = self.serving.send_replace(Serving { address, bind });
    }
}

impl Listener for Moving {
    type Io = TcpStream;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            let asked = {
                let Self { inner, wanted, .. } = self;

                let Some(inner) = inner.as_mut() else {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                };

                tokio::select! {
                    biased;

                    accepted = Listener::accept(inner) => return accepted,
                    Ok(()) = wanted.changed() => true,
                }
            };

            if asked {
                self.rebind().await;
            }
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        match self.inner.as_ref() {
            Some(inner) => inner.local_addr(),
            None => Err(io::Error::other("livemix is between addresses")),
        }
    }
}

/// A task that is stopped when the thing holding it goes.
pub(crate) struct Stops(tokio::task::JoinHandle<()>);

impl Drop for Stops {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Say what the stored address is, and say it again whenever it changes.
pub(crate) fn watch_wanted(
    shared: crate::Shared,
    wanted: watch::Sender<Option<api::Bind>>,
) -> Stops {
    let client = shared.notify_client();
    Stops(tokio::spawn(publish(shared, client, wanted)))
}

async fn publish(
    shared: crate::Shared,
    client: crate::SharedClient,
    wanted: watch::Sender<Option<api::Bind>>,
) {
    loop {
        let stored = shared
            .shared()
            .config()
            .lock()
            .get(&api::ServerConfig::KEY)
            .and_then(api::ServerConfig::decode)
            .and_then(|config| config.bind);

        wanted.send_if_modified(|current| {
            if *current == stored {
                return false;
            }

            *current = stored;
            true
        });

        while client.next().is_some() {}

        client.notified().await;
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    /// Drive the listener the way `axum::serve` does, handing back whatever it
    /// accepts.
    fn accepting(mut listener: Moving) -> tokio::sync::mpsc::UnboundedReceiver<TcpStream> {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();

        tokio::spawn(async move {
            loop {
                let (io, _) = listener.accept().await;

                if tx.send(io).is_err() {
                    break;
                }
            }
        });

        rx
    }

    /// Wait until the socket reports itself somewhere other than `was`.
    async fn moved(serving: &watch::Sender<Serving>, was: &str) -> String {
        for _ in 0..2_000 {
            let now = serving.borrow().address.clone();

            if now != was {
                return now;
            }

            tokio::task::yield_now().await;
        }

        panic!("the listener never moved off {was}");
    }

    /// **The address moves and what was already accepted keeps carrying.**
    #[tokio::test]
    async fn a_listener_moves_without_dropping_what_it_accepted() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a socket");
        let first = listener.local_addr().expect("an address").to_string();

        let (asked, wanted) = watch::channel(None);
        let (serving, _reading) = watch::channel(Serving {
            address: first.clone(),
            bind: None,
        });

        let mut accepted = accepting(Moving::new(listener, wanted, serving.clone()));

        let mut client = TcpStream::connect(&first).await.expect("a connection");
        let mut held = accepted.recv().await.expect("the connection to arrive");

        asked.send_replace(Some(api::Bind {
            host: "127.0.0.1".to_owned(),
            port: 0,
        }));

        let second = moved(&serving, &first).await;
        assert_ne!(second, first, "the socket did not move");

        held.write_all(b"still here").await.expect("a write");
        let mut buf = [0u8; 10];
        client.read_exact(&mut buf).await.expect("a read");
        assert_eq!(&buf, b"still here");

        let mut fresh = TcpStream::connect(&second).await.expect("a connection");
        let mut arrived = accepted.recv().await.expect("the new connection");
        fresh.write_all(b"hello").await.expect("a write");
        let mut buf = [0u8; 5];
        arrived.read_exact(&mut buf).await.expect("a read");
        assert_eq!(&buf, b"hello");

        asked.send_replace(Some(api::Bind {
            host: "192.0.2.1".to_owned(),
            port: 0,
        }));

        for _ in 0..200 {
            tokio::task::yield_now().await;
        }

        assert_eq!(
            serving.borrow().address,
            second,
            "a bind that failed did not leave livemix where it was"
        );

        let mut again = TcpStream::connect(&second).await.expect("still listening");
        let mut arrived = accepted
            .recv()
            .await
            .expect("a connection after the failure");
        again.write_all(b"there").await.expect("a write");
        let mut buf = [0u8; 5];
        arrived.read_exact(&mut buf).await.expect("a read");
        assert_eq!(&buf, b"there");
    }
}
