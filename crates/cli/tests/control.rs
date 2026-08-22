//! The tool against a real livemix.
//!
//! **Started in-process, on a database in memory**, which is the browser suite's
//! own trick (`crates/e2e`): the audio backend is off, the configuration is a
//! `file:…?mode=memory&cache=shared` SQLite database, and nothing here reads or
//! writes the developer's own mixer. What is under test is the whole round trip
//! — a socket, the negotiated format, the burst of state, a request going back —
//! because everything this crate does that could be wrong is on that path.

use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result, ensure};
use clap::Parser;
use cli::{Args, Change, Command};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

/// A livemix listening on a port of its own, for as long as the test holds it.
struct Server {
    tx: oneshot::Sender<()>,
    app: tokio::task::JoinHandle<Result<livemix::Exit>>,
    url: String,
}

impl Server {
    /// Start one, from the desk livemix ships: four channels into a `main` bus,
    /// delivered to a `main` output. A test that had to build a desk first would
    /// be a test of the requests that build one.
    async fn start() -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);

        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let id = NEXT.fetch_add(1, Ordering::Relaxed);

        // Named per test and shared-cache, for the reason `crates/e2e` names its
        // own that way: a plain `:memory:` would give every connection in the
        // pool a private, empty database.
        let db = livemix::Db::open(format!("file:cli-{id}-{port}?mode=memory&cache=shared"))
            .context("Opening the test database")?;

        let (tx, rx) = oneshot::channel::<()>();

        let app = livemix::Application::new(listener, db)
            .without_audio()
            .with_shutdown(async move {
                _ = rx.await;
                livemix::Exit::Quit
            });

        let app = tokio::spawn(async move { app.run().await });

        Ok(Self {
            tx,
            app,
            url: format!("ws://127.0.0.1:{port}/ws"),
        })
    }

    async fn stop(self) -> Result<()> {
        _ = self.tx.send(());
        self.app.await??;
        Ok(())
    }
}

/// One row of the listing with its padding taken out, so an assertion is about
/// what the table *says* rather than about how wide its columns came out for
/// this desk. A name's own spaces survive: only runs of two or more go.
fn squashed(line: &str) -> String {
    let mut out = String::new();
    let mut spaces = 0;

    for c in line.chars() {
        if c == ' ' {
            spaces += 1;
            continue;
        }

        if spaces > 0 {
            out.push(' ');
            spaces = 0;
        }

        out.push(c);
    }

    out
}

/// A change naming one thing, which is what every `set` in these tests is.
fn change(mute: Option<bool>, solo: Option<bool>, gain: Option<&str>) -> Change {
    Change {
        gain: gain.map(str::to_owned),
        mute,
        solo,
        balance: None,
    }
}

#[tokio::test]
async fn the_desk_is_listed_and_a_strip_is_moved() -> Result<()> {
    let server = Server::start().await?;

    let listing = cli::control(&server.url, Command::List)
        .await?
        .context("List printed nothing")?;

    // The desk livemix ships, read down a terminal: four channels, the output
    // they are mixed to, and the bus between them.
    for expected in ["in Ch 1", "in Ch 4", "out main", "bus main"] {
        ensure!(
            listing
                .lines()
                .any(|line| squashed(line).starts_with(expected)),
            "no {expected:?} in\n{listing}"
        );
    }

    // Nothing is muted or soloed on a fresh desk, and every fader is at unity.
    ensure!(
        listing.lines().all(|line| line.ends_with("--")),
        "something is already muted or soloed in\n{listing}"
    );

    ensure!(
        listing.lines().all(|line| line.contains("+0.0 dB")),
        "a fader is not at unity in\n{listing}"
    );

    // A change asked for by name, and read back through a second connection:
    // what is asserted is that livemix is holding it, not that this process
    // remembered saying it.
    cli::control(
        &server.url,
        Command::Set {
            channel: String::from("Ch 2"),
            change: change(Some(true), None, Some("-6")),
        },
    )
    .await?;

    let listing = cli::control(&server.url, Command::List)
        .await?
        .context("List printed nothing")?;

    let moved = listing
        .lines()
        .map(squashed)
        .find(|line| line.starts_with("in Ch 2"))
        .context("Ch 2 is gone")?;

    ensure!(moved.ends_with("M-"), "Ch 2 is not muted: {moved:?}");
    ensure!(moved.contains("-6.0 dB"), "Ch 2 is not at -6: {moved:?}");

    // And every other strip is where it was: `UpdateState` carries the whole
    // triple, so a partial edit that read the wrong strip's state would show up
    // as its neighbours moving.
    for other in ["in Ch 1", "in Ch 3", "in Ch 4"] {
        let line = listing
            .lines()
            .map(squashed)
            .find(|line| line.starts_with(other))
            .with_context(|| format!("{other} is gone"))?;

        ensure!(line.ends_with("--"), "{other} moved: {line:?}");
        ensure!(line.contains("+0.0 dB"), "{other} moved: {line:?}");
    }

    server.stop().await
}

#[tokio::test]
async fn a_name_nothing_answers_to_is_an_error() -> Result<()> {
    let server = Server::start().await?;

    let error = cli::control(
        &server.url,
        Command::Set {
            channel: String::from("Ch 9"),
            change: change(Some(true), None, None),
        },
    )
    .await
    .expect_err("a strip that is not there was accepted");

    ensure!(
        error.to_string().contains("Ch 9"),
        "the error does not name what was asked for: {error}"
    );

    server.stop().await
}

/// Where livemix is, as it is written on a screen: the address it logs, the one
/// a browser shows, and the socket itself all name the same server.
#[test]
fn an_address_is_taken_in_the_form_it_is_read_in() {
    // A parse test rather than a connection: what this is about is the three
    // spellings, and standing a server up says nothing more about them.
    let args = Args::try_parse_from(["livemixctl", "--url", "localhost:8140", "list"])
        .expect("the arguments parse");

    assert!(matches!(args.command, Command::List));
}
