//! `livemixctl`: the mixer from a terminal.
//!
//! livemix's websocket API is the only way in, and nothing here is a second route
//! to the model: a fader moved from a shell is `UpdateState` arriving on a socket,
//! reported to every browser like anyone else's edit.
//!
//! There is no fixed address to assume — the default launch is `--bind
//! localhost:0` — so the running mixer is asked, and `--url` or `LIVEMIX_URL`
//! overrules that. See [`mod@locate`].
//!
//! It reaches every strip that carries a fader, which is [`api::ControlTarget`].
//! A send is a fader too and is deliberately not here: it is named by a pair, and
//! there is no one-word way to say that on a command line.

mod channel;
mod locate;
mod state;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Args as ClapArgs, Parser, Subcommand};
use musli_web::api::Format;
use musli_web::tungstenite029::prelude::*;

use self::channel::Selector;
use self::state::Strips;

/// How long to wait for livemix to state everything it is holding.
const STATE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

#[derive(Parser)]
#[command(
    name = "livemixctl",
    about = "Control a running livemix over its websocket API",
    version
)]
pub struct Args {
    #[clap(long, global = true, env = "LIVEMIX_URL")]
    pub url: Option<String>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    List,
    Set {
        channel: String,
        #[command(flatten)]
        change: Change,
    },
}

/// What one `set` is changing. A struct rather than four subcommands, so that
/// muting a strip while pulling it down is one command and one round trip.
#[derive(ClapArgs)]
pub struct Change {
    #[clap(long, allow_hyphen_values = true)]
    pub gain: Option<String>,
    #[clap(long, num_args = 0..=1, default_missing_value = "true")]
    pub mute: Option<bool>,
    #[clap(long, num_args = 0..=1, default_missing_value = "true")]
    pub solo: Option<bool>,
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
async fn url(args: &Args) -> Result<String> {
    if let Some(url) = &args.url {
        return Ok(websocket_url(url));
    }

    if let Some(url) = locate::discover().await {
        return Ok(websocket_url(&url));
    }

    tracing::debug!(
        "Nothing said where livemix is; trying {}",
        locate::DEFAULT_URL
    );
    Ok(websocket_url(locate::DEFAULT_URL))
}

/// The three spellings of one address, said the one way the socket wants.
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

        // What the tray actually publishes, brackets and all: an IPv6 literal
        // is bracketed because the colons in it are otherwise the one before
        // the port, and nothing here may take that apart.
        assert_eq!(websocket_url("http://[::1]:8140"), "ws://[::1]:8140/ws");
    }
}
