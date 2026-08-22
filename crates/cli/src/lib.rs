//! `livemixctl`: the mixer from a terminal.
//!
//! livemix's websocket API is the only way in — the browser uses it, and so does
//! this. Nothing here is a second route to the model: a fader moved from a shell
//! is `UpdateState` arriving on a socket, reported to every browser like anyone
//! else's edit, which is what makes a script and a hand the same kind of client.
//!
//! # Where livemix is
//!
//! There is no fixed address to assume: the default launch is `--bind
//! localhost:0`, a port nobody chose. So `--url` says where, and with nothing
//! said the stored `server` row is read out of livemix's own configuration
//! database — the same row `livemix` itself reads before binding, through the
//! same call, because two answers to where livemix listens is one too many.
//!
//! A database that names no port (the default, which is what the operating
//! system picks) leaves nothing to go on, and that is what `--url` is for: the
//! address is logged at startup and shown in the browser's status bar.
//!
//! # What it can reach
//!
//! Every strip that carries a fader — input and output ports, buses, DCAs —
//! which is [`api::ControlTarget`], the same set the surface draws. A send is a
//! fader too and is deliberately *not* here yet: it is named by a pair (which
//! bus, from which port) and there is no one-word way to say that on a command
//! line.

mod channel;
mod state;

use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Args as ClapArgs, Parser, Subcommand};
use musli_web::api::Format;
use musli_web::tungstenite029::prelude::*;

use self::channel::Selector;
use self::state::Strips;

/// How long to wait for livemix to state everything it is holding.
///
/// The burst is one message per port, bus, DCA and configuration value, so it is
/// bounded by the size of the desk rather than by anything that can hang; this
/// is only here so a socket that opens and then says nothing ends as an error
/// rather than as a command that never returns.
const STATE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

#[derive(Parser)]
#[command(
    name = "livemixctl",
    about = "Control a running livemix over its websocket API",
    version
)]
pub struct Args {
    /// Where livemix is listening, as `host:port`, `http://host:port` or
    /// `ws://host:port/ws`.
    ///
    /// With nothing said, the address stored in livemix's configuration
    /// database is used.
    #[clap(long, global = true)]
    pub url: Option<String>,
    /// Custom path to the database the address is read from. The same flag
    /// `livemix` itself takes, so a second mixer is reached by naming the same
    /// database it was started with.
    #[clap(long, global = true)]
    pub db: Option<PathBuf>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// List every strip that carries a fader, and what it is set to.
    List,
    /// Change what one strip is set to.
    ///
    /// Every flag left out is left alone, so this is a partial edit rather than
    /// a restatement: gain, mute and solo travel to the server together (they
    /// are one request, because a solo can move another strip's mute), and what
    /// is not being changed is sent back as it was read.
    Set {
        /// Which strip: its name, or its identifier. Prefix with `in:`, `out:`,
        /// `bus:` or `dca:` where a name is used more than once.
        channel: String,
        #[command(flatten)]
        change: Change,
    },
}

/// What one `set` is changing. A struct rather than four subcommands, so that
/// muting a strip while pulling it down is one command and one round trip.
#[derive(ClapArgs)]
pub struct Change {
    /// Where the fader goes, in decibels. `-inf` is all the way down.
    #[clap(long, allow_hyphen_values = true)]
    pub gain: Option<String>,
    /// Whether the strip is muted.
    #[clap(long, num_args = 0..=1, default_missing_value = "true")]
    pub mute: Option<bool>,
    /// Whether the strip is soloed.
    #[clap(long, num_args = 0..=1, default_missing_value = "true")]
    pub solo: Option<bool>,
    /// Where the strip sits between its channels, from -1 (fully left) through
    /// 0 (centred) to +1 (fully right).
    #[clap(long, allow_hyphen_values = true)]
    pub balance: Option<f32>,
}

impl Change {
    /// Whether this asks for anything at all. A `set` naming no change is a
    /// mistake worth saying out loud rather than a round trip that does
    /// nothing.
    fn is_empty(&self) -> bool {
        self.gain.is_none() && self.mute.is_none() && self.solo.is_none() && self.balance.is_none()
    }
}

pub async fn run(args: Args) -> Result<()> {
    let url = url(&args).await?;

    if let Some(out) = control(&url, args.command).await? {
        print!("{out}");
    }

    Ok(())
}

/// One command against one livemix, answering whatever there is to print.
///
/// Split from [`run`] so that it can be called against a livemix started
/// in-process, which is how this crate's own tests reach a real server without
/// a subprocess and without a port anybody has to guess.
pub async fn control(url: &str, command: Command) -> Result<Option<String>> {

    // Descriptive, for the reason `crates/web` asks for it: a configuration
    // value crosses as `musli::value::Value`, and decoding one asks the decoder
    // what it is looking at. A name is a configuration value, so a strip has no
    // name at all over a format that cannot answer.
    let mut service = ws::connect(url)
        .format(Format::Descriptive)
        // One command, one connection: a socket that drops mid-command should
        // end the command, not silently reconnect and leave it hanging.
        .reconnect(false)
        .on_error(|error| tracing::debug!("Websocket: {error}"))
        .build();

    let handle = service.handle().clone();
    let state = handle.on_broadcast::<api::State>();

    let driver = tokio::spawn(async move {
        if let Err(error) = service.run().await {
            tracing::debug!("Websocket service: {error}");
        }
    });

    let result = talk(&handle, state, command).await;

    handle.close();
    _ = driver.await;
    result
}

/// Everything that happens over an open socket, so that closing it is one place
/// rather than one per way out.
async fn talk(
    handle: &ws::Handle,
    state: ws::Listener<api::State>,
    command: Command,
) -> Result<Option<String>> {
    handle
        .wait_until_open()
        .await
        .map_err(|error| anyhow!("{error}"))
        .context("Connecting to livemix")?;

    let strips = tokio::time::timeout(STATE_TIMEOUT, Strips::collect(state))
        .await
        .context("livemix did not finish stating what it is holding")??;

    match command {
        Command::List => Ok(Some(strips.table())),
        Command::Set { channel, change } => {
            if change.is_empty() {
                bail!("Nothing to set: name at least one of --gain, --mute, --solo or --balance");
            }

            let selector = Selector::parse(&channel);
            let strip = strips.find(&selector)?;
            strip.apply(handle, &change).await?;
            Ok(None)
        }
    }
}

/// Where to point the socket.
///
/// `--url` is taken as written, in whichever of the three spellings a person
/// would reach for; anything else is the stored address, read through livemix's
/// own `Db` so that this and the server cannot come to disagree about what is
/// stored.
async fn url(args: &Args) -> Result<String> {
    if let Some(url) = &args.url {
        return Ok(websocket_url(url));
    }

    let path = match &args.db {
        Some(db) => db.clone(),
        None => directories_next::ProjectDirs::from("se", "tedro", "livemix")
            .context("No configuration directory for this platform")?
            .config_dir()
            .join("livemix.db"),
    };

    // Asked before it is opened, because `Db::open` *makes* one: a mixer that
    // has never run would otherwise be answered with an empty database it had
    // just been given, and then with a puzzle about why it names no address.
    if !path.exists() {
        bail!(
            "No configuration database at {}. Pass --url, or --db if livemix \
             was started against another one.",
            path.display()
        );
    }

    let db = livemix::Db::open(&path)
        .with_context(|| anyhow!("Opening {}", path.display()))?;

    let bind = db
        .server_config()
        .await
        .with_context(|| anyhow!("Reading {}", path.display()))?
        .and_then(|config| config.bind)
        .filter(|bind| !bind.is_random())
        .with_context(|| {
            anyhow!(
                "{} names no fixed address, so where livemix is listening is \
                 whatever the operating system gave it. Pass --url; the address \
                 is logged at startup and shown in the status bar.",
                path.display()
            )
        })?;

    Ok(websocket_url(&bind.to_string()))
}

/// The three spellings of one address, said the one way the socket wants.
///
/// A person reaches for whichever of them is already on the screen — the
/// `host:port` livemix logs, the `http://` a browser is showing — and none of
/// them is wrong about where livemix is.
fn websocket_url(url: &str) -> String {
    let url = url.trim();

    if let Some(rest) = url.strip_prefix("http://") {
        return format!("ws://{}", with_path(rest));
    }

    if let Some(rest) = url.strip_prefix("https://") {
        return format!("wss://{}", with_path(rest));
    }

    if url.starts_with("ws://") || url.starts_with("wss://") {
        let (scheme, rest) = url.split_once("://").unwrap_or(("ws", url));
        return format!("{scheme}://{}", with_path(rest));
    }

    format!("ws://{}", with_path(url))
}

/// The endpoint livemix serves, added where the address stops at the host.
fn with_path(rest: &str) -> String {
    let rest = rest.trim_end_matches('/');

    if rest.contains('/') {
        return rest.to_owned();
    }

    format!("{rest}/ws")
}

#[cfg(test)]
mod tests {
    use super::websocket_url;

    #[test]
    fn every_way_of_writing_an_address_reaches_the_socket() {
        for written in [
            "localhost:8140",
            "http://localhost:8140",
            "http://localhost:8140/",
            "ws://localhost:8140",
            "ws://localhost:8140/ws",
        ] {
            assert_eq!(
                websocket_url(written),
                "ws://localhost:8140/ws",
                "{written} does not reach the socket"
            );
        }

        assert_eq!(
            websocket_url("https://mixer.example:443"),
            "wss://mixer.example:443/ws"
        );
    }
}
