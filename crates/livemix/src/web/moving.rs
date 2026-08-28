//! The listening socket, moved without disturbing anybody already connected.
//!
//! `axum::serve` owns its listener for as long as it runs, so the obvious way to
//! move the address is to restart the server, which costs the whole process (see
//! [`RestartRequest`](api::RestartRequest)). `with_graceful_shutdown` cannot
//! stand in for it: its signal serves two purposes, and the same
//! `signal_tx.closed()` that breaks the accept loop is awaited inside every
//! connection task, so there is no way to stop accepting without ending every
//! open websocket. Checked in axum's source rather than inferred from its docs.
//!
//! So the socket moves underneath the server instead: `axum::serve` never stops,
//! and what it accepts from changes. Nobody connected notices — a listening
//! socket is only how a connection was made, and closing it does not touch
//! anything already accepted.
//!
//! Break before make, which is the opposite of the way datagrams are moved (see
//! [`crate::network::taking`]): two listeners cannot hold one port, and a
//! wildcard conflicts with a specific one exactly as two specifics would, so
//! binding first is impossible for a same-port move. And there is nothing to
//! overlap for, since nothing is in flight to a listening socket. The cost is
//! that a connection arriving in the gap is refused.
//!
//! A move that fails leaves the mixer reachable, which is the opposite of what
//! datagrams do: failing closed is right when a setting's purpose is to deny
//! something and wrong when it is only to relocate something. So a bind that
//! fails goes back to the address that was working, which is free because this is
//! what released it.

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
            // Nothing stored is not an instruction to move anywhere. It means
            // whatever this process was launched with still stands, which is
            // what is already bound.
            return false;
        };

        let wanted = bind.to_string();

        // Already there. Compared against the setting in force rather than
        // against the resolved address, so that a row rewritten with the same
        // value does not drop a socket for nothing — and so that `localhost`,
        // which resolves to something spelled differently, is not read as a
        // change every time.
        if self.serving.borrow().bind.as_ref() == Some(&bind) {
            return false;
        }

        // **Where it is now, so there is somewhere to go back to.** Read off the
        // socket rather than off the last request: this is the resolved form,
        // which is what will bind again without having to be resolved twice.
        let previous = match self.inner.as_ref().map(TcpListener::local_addr) {
            Some(Ok(address)) => address.to_string(),
            _ => {
                tracing::warn!("Could not read the address livemix is on; not moving it");
                return false;
            }
        };

        // **Let go, and this is the line that does it.** Taking the socket drops
        // it, and dropping it is what frees the port. A wildcard address will
        // not bind while a specific one holds the port — `0.0.0.0:8140` against
        // `127.0.0.1:8140` is `AddrInUse`, `SO_REUSEADDR` or not — so keeping
        // the old one as insurance is not an option that exists. What stands in
        // for insurance is that this address was serving a moment ago and can be
        // taken again.
        //
        // Dropped rather than aborted, and the difference is the whole reason
        // this is simpler than moving the datagram socket: that one is owned by
        // a task, where `abort` only *asks* and the port is not free until the
        // task actually stops. This listener is owned here, so it is gone by the
        // time the next line runs.
        self.inner = None;

        // Let go first. A wildcard address will not bind while a specific one
        // holds the port, so the old socket cannot be kept as insurance; what
        // stands in for insurance is that this address was working a moment ago
        // and can be taken again.
        //
        // Dropped rather than aborted, and that difference matters: this is a
        // socket owned here, so letting it go is done by the time the next line
        // runs. The datagram socket is owned by a task, where `abort` only asks
        // and the port is not free until the task actually stops.
        // What is in force now, so that a bind which fails can be put back
        // exactly as it was rather than approximately.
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

                // **Back to where it was, rather than nowhere.**
                //
                // The rule, because it is the opposite of what the datagram
                // socket does and would otherwise get applied by feel: *failing
                // closed is right when a setting's purpose is to deny something,
                // and wrong when it is only to relocate something.* Pinning
                // where datagrams arrive is a restriction — a desk keeping a mix
                // off the house wifi — so an address that cannot be honoured
                // must stop them rather than quietly widen. An address to listen
                // on denies nobody anything, and there is nothing underneath it:
                // a browser *is* the socket, where a peer link still has the
                // control socket. Failing closed here would not protect anyone,
                // it would just cost the mixer.
                //
                // Anybody already connected has not noticed any of this, and new
                // connections are refused only for as long as these two binds
                // take.
                match TcpListener::bind(&previous).await {
                    Ok(listener) => self.replace(listener, &previous, held),
                    // Nothing left to do about it here. The mixer is still
                    // running and everybody already connected is still
                    // connected; what is lost is anybody arriving from now on,
                    // which is worth saying loudly.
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
        // The resolved address rather than the one asked for: `:0` is a port
        // nobody has chosen yet and `localhost` is not an address, and what a
        // page needs is what a browser could actually be typed into.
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
            // Borrowed field by field so that the select holds nothing of `self`
            // once it is done: `rebind` needs all of it, and it is called below
            // rather than inside an arm for that reason alone.
            let asked = {
                let Self { inner, wanted, .. } = self;

                let Some(inner) = inner.as_mut() else {
                    // Only reachable if a rebind left nothing bound, which it
                    // does not: it puts back the address it had. Waiting is the
                    // safe answer to a state that should not exist — the
                    // alternative is a busy loop on `None`.
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                };

                tokio::select! {
                    // Biased so that a connection already waiting is taken
                    // before a move is acted on. Neither starves the other — a
                    // move is a rare edit — but a socket about to be closed
                    // should hand over what it has already been given rather
                    // than refuse it.
                    biased;

                    // The *trait's* accept rather than the inherent one, which
                    // is what the shadowing here would pick anyway and is the
                    // one that should be picked: axum's own impl for
                    // `TcpListener` already logs and retries, and the trait
                    // makes that this listener's responsibility. Borrowing it
                    // means an `EMFILE` is handled exactly as it would be
                    // without any of this in the way.
                    accepted = Listener::accept(inner) => return accepted,
                    // The stored address changed. Not `is_ok()`: a closed
                    // channel means nothing will ever ask for a move again,
                    // which is not a reason to stop accepting, so the arm simply
                    // stops firing.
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

        // A browser, connected before anything moves.
        let mut client = TcpStream::connect(&first).await.expect("a connection");
        let mut held = accepted.recv().await.expect("the connection to arrive");

        // Move it. Port zero again, so the operating system picks one and the
        // test cannot collide with whatever else is on this machine.
        asked.send_replace(Some(api::Bind {
            host: "127.0.0.1".to_owned(),
            port: 0,
        }));

        let second = moved(&serving, &first).await;
        assert_ne!(second, first, "the socket did not move");

        // **The connection made through the old listener is untouched.** Both
        // ways, because a websocket is both.
        held.write_all(b"still here").await.expect("a write");
        let mut buf = [0u8; 10];
        client.read_exact(&mut buf).await.expect("a read");
        assert_eq!(&buf, b"still here");

        // And the new address is the one accepting now.
        let mut fresh = TcpStream::connect(&second).await.expect("a connection");
        let mut arrived = accepted.recv().await.expect("the new connection");
        fresh.write_all(b"hello").await.expect("a write");
        let mut buf = [0u8; 5];
        arrived.read_exact(&mut buf).await.expect("a read");
        assert_eq!(&buf, b"hello");

        // An address this machine does not have. TEST-NET-1 from RFC 5737,
        // reserved for documentation, so it cannot be one the host happens to
        // own.
        asked.send_replace(Some(api::Bind {
            host: "192.0.2.1".to_owned(),
            port: 0,
        }));

        // Nothing moved, and what was serving is still serving: a failed move
        // must not cost the mixer the address it had.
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

// What to do about an accept that failed is deliberately *not* here. The
// `Listener` contract makes it this listener's business, and the answer is to
// hand it to axum's own impl for `TcpListener` by calling the trait method
// rather than the inherent one: a process out of file descriptors will accept
// again once something closes, and a copy of that logic here would be a second
// place for it to drift.
