//! The tool against a real livemix.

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

        let db = livemix::Db::open(format!("file:cli-{id}-{port}?mode=memory&cache=shared"))
            .context("Opening the test database")?;

        let (tx, rx) = oneshot::channel::<()>();

        let app = livemix::testing::application(listener, db)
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

/// Run one command, answering what it printed.
async fn run(server: &Server, command: Command) -> Result<String> {
    Ok(cli::control(&server.url, command)
        .await?
        .unwrap_or_default())
}

fn get(address: &str) -> Command {
    Command::Get {
        address: address.to_owned(),
    }
}

#[tokio::test]
async fn the_desk_is_listed_and_a_strip_is_moved() -> Result<()> {
    let server = Server::start().await?;

    let listing = run(&server, Command::List { kind: None }).await?;

    for expected in [
        "input Ch 1",
        "input Ch 4",
        "output main",
        "bus main",
        "send Ch 1 to main",
        "routing Routing route",
        "desk Desk global",
    ] {
        ensure!(
            listing
                .lines()
                .any(|line| squashed(line).starts_with(expected)),
            "no {expected:?} in\n{listing}"
        );
    }

    cli::control(
        &server.url,
        Command::Set {
            target: String::from("Ch 2"),
            value: None,
            change: change(Some(true), None, Some("-6")),
        },
    )
    .await?;

    ensure!(run(&server, get("Ch 2/gain")).await? == "-6.0 dB\n");
    ensure!(run(&server, get("Ch 2/mute")).await? == "on\n");

    for other in ["Ch 1", "Ch 3", "Ch 4"] {
        let gain = run(&server, get(&format!("{other}/gain"))).await?;
        ensure!(gain == "+0.0 dB\n", "{other} moved: {gain:?}");

        let mute = run(&server, get(&format!("{other}/mute"))).await?;
        ensure!(mute == "off\n", "{other} muted: {mute:?}");
    }

    server.stop().await
}

#[tokio::test]
async fn a_parameter_is_set_toggled_and_read_by_address() -> Result<()> {
    let server = Server::start().await?;

    let set = run(
        &server,
        Command::Set {
            target: String::from("Ch 1/gain"),
            value: Some(String::from("-3")),
            change: change(None, None, None),
        },
    )
    .await?;

    ensure!(set == "-3.0 dB\n", "{set:?}");

    let toggled = run(
        &server,
        Command::Toggle {
            address: String::from("Ch 1/mute"),
        },
    )
    .await?;

    ensure!(toggled == "on\n", "{toggled:?}");

    let params = run(
        &server,
        Command::Params {
            entity: String::from("in:Ch 1"),
        },
    )
    .await?;

    let gain = params
        .lines()
        .map(|line| squashed(line.trim()))
        .find(|line| line.starts_with("gain "))
        .with_context(|| format!("no gain in\n{params}"))?;

    ensure!(gain.contains("-3.0 dB -inf..12 dB"), "{gain:?}");

    let address = gain
        .rsplit(' ')
        .next()
        .context("the line names no address")?
        .to_owned();

    ensure!(address.ends_with("/gain"), "{address:?}");
    ensure!(run(&server, get(&address)).await? == "-3.0 dB\n");

    let bus = run(
        &server,
        Command::Params {
            entity: String::from("bus:main"),
        },
    )
    .await?;

    ensure!(
        bus.lines()
            .any(|line| squashed(line).starts_with("send Ch 1 to main")),
        "the send standing on the bus is not shown in\n{bus}"
    );

    let error = cli::control(
        &server.url,
        Command::Toggle {
            address: String::from("Ch 1/gain"),
        },
    )
    .await
    .expect_err("a level was toggled");

    ensure!(error.to_string().contains("not a switch"), "{error}");

    server.stop().await
}

#[tokio::test]
async fn a_listing_narrows_to_one_kind() -> Result<()> {
    let server = Server::start().await?;

    let listing = run(
        &server,
        Command::List {
            kind: Some(String::from("bus")),
        },
    )
    .await?;

    ensure!(!listing.is_empty(), "nothing listed");
    ensure!(
        listing.lines().all(|line| line.starts_with("bus ")),
        "something other than a bus in\n{listing}"
    );

    let error = cli::control(
        &server.url,
        Command::List {
            kind: Some(String::from("nonesuch")),
        },
    )
    .await
    .expect_err("a kind that does not exist was accepted");

    ensure!(error.to_string().contains("nonesuch"), "{error}");

    server.stop().await
}

#[tokio::test]
async fn a_name_nothing_answers_to_is_an_error() -> Result<()> {
    let server = Server::start().await?;

    let error = cli::control(
        &server.url,
        Command::Set {
            target: String::from("Ch 9"),
            value: None,
            change: change(Some(true), None, None),
        },
    )
    .await
    .expect_err("a strip that is not there was accepted");

    ensure!(
        error.to_string().contains("Ch 9"),
        "the error does not name what was asked for: {error}"
    );

    let error = cli::control(&server.url, get("Ch 9/gain"))
        .await
        .expect_err("an address naming nothing was read");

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
    let args = Args::try_parse_from(["livemixctl", "--url", "localhost:8140", "list"])
        .expect("the arguments parse");

    assert!(matches!(args.command, Command::List { kind: None }));
}
