//! `livemixctl`: the mixer from a terminal.

mod channel;
mod locate;
mod params;
mod state;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Args as ClapArgs, Parser, Subcommand};
use musli_web::api::Format;
use musli_web::tungstenite029::prelude::*;

use self::channel::Selector;
use self::state::Strips;

/// How long to wait for livemix to state everything it is holding.
const STATE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

const ABOUT: &str = "Control a running livemix over its websocket API";

const LONG_ABOUT: &str = "\
Control a running livemix over its websocket API.

Everything on the desk that can be changed has an address: the thing it
belongs to, a slash, and the parameter. Things are inputs, outputs, buses,
sends, DCAs, effects, tracks, the routing matrix and the desk itself.

An address can be written with names, as `Ch 1/gain`, `bus:main/mute` or
`Ch 1/compressor/threshold`, or exactly as `list` and `params` print it, as
`in:AAAAAAAAAAE/gain`. A name can carry a kind in front (`in:`, `out:`,
`bus:`, `send:`, `dca:`, `fx:`, `track:`) when two things share it, and an
effect is named after the strip it sits on.

Values are written the way they read: `-6`, `-6dB` or `-inf` for a level,
`on` or `off` for a switch, `440 Hz` for a frequency, and a choice by its
name.";

const AFTER_HELP: &str = "\
Examples:
  livemixctl list
  livemixctl list --kind bus
  livemixctl params 'Ch 1'
  livemixctl get 'Ch 1/gain'
  livemixctl set 'Ch 1/gain' -6
  livemixctl set 'Ch 1/compressor/threshold' '-20 dB'
  livemixctl toggle 'Ch 1/mute'
  livemixctl set 'Ch 2' --gain -10 --mute
  livemixctl toggle 'route/Ch 1 to main'";

#[derive(Parser)]
#[command(
    name = "livemixctl",
    about = ABOUT,
    long_about = LONG_ABOUT,
    after_help = AFTER_HELP,
    version = buildinfo::describe(env!("CARGO_PKG_VERSION"))
)]
pub struct Args {
    /// Where livemix is, as `host:port`, an `http://` address or a `ws://`
    /// one. Without it, the running livemix on this desktop is asked for,
    /// and `localhost:8140` is tried last.
    #[clap(long, global = true, env = "LIVEMIX_URL")]
    pub url: Option<String>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// List everything on the desk that has parameters: kind, name and id.
    ///
    /// Effects and sends are indented under the strip or bus they stand on.
    /// Use a name or an id from here with `params`, or in an address.
    List {
        /// Only things of this kind: input, output, bus, send, dca, effect,
        /// track, routing or desk.
        #[clap(long)]
        kind: Option<String>,
    },
    /// Show one thing's parameters, where each stands, and its address.
    ///
    /// Whatever stands on it is shown too: a strip's effects, a bus's sends.
    /// Write effects as `strip/effect`, as in `params 'Ch 1/eq'`.
    Params {
        /// A name or id from `list`, such as `Ch 1`, `bus:main` or `Routing`.
        entity: String,
    },
    /// Print where one parameter stands.
    Get {
        /// The parameter's address, such as `Ch 1/gain`.
        address: String,
    },
    /// Set a parameter to a value, or move a strip with the flags.
    ///
    /// With a value, TARGET is an address: `set 'Ch 1/gain' -6`. With
    /// flags, TARGET is a strip, and several changes go in one command:
    /// `set 'Ch 1' --gain -6 --mute`. The value set is printed.
    Set {
        /// An address, or a strip when the flags are used.
        target: String,
        /// The value, written the way it reads: `-6`, `-inf`, `on`, `440 Hz`.
        #[clap(allow_hyphen_values = true)]
        value: Option<String>,
        #[command(flatten)]
        change: Change,
    },
    /// Flip a switch, such as a mute or a route, or fire a trigger, such as
    /// `global/midi-panic`. The new position is printed.
    Toggle {
        /// The switch's address, such as `Ch 1/mute`.
        address: String,
    },
}

/// What one `set` is changing. A struct rather than four subcommands, so that
/// muting a strip while pulling it down is one command and one round trip.
#[derive(ClapArgs)]
pub struct Change {
    /// The strip's fader, in decibels, or `-inf`.
    #[clap(long, allow_hyphen_values = true)]
    pub gain: Option<String>,
    /// Mute the strip, or `--mute=false` to unmute it.
    #[clap(long, num_args = 0..=1, default_missing_value = "true")]
    pub mute: Option<bool>,
    /// Solo the strip, or `--solo=false` to take the solo off.
    #[clap(long, num_args = 0..=1, default_missing_value = "true")]
    pub solo: Option<bool>,
    /// The strip's balance, from -1 (left) to 1 (right).
    #[clap(long, allow_hyphen_values = true)]
    pub balance: Option<f32>,
}

impl Change {
    /// Whether this asks for anything at all.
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
    let mut service = ws::connect(url)
        .format(Format::Descriptive)
        .reconnect(false)
        .on_error(|error| tracing::debug!("Websocket: {error}"))
        .build();

    let handle = service.handle().clone();
    let protocol = handle.on_broadcast::<api::Protocol>();
    let state = handle.on_broadcast::<api::State>();

    let driver = tokio::spawn(async move {
        if let Err(error) = service.run().await {
            tracing::debug!("Websocket service: {error}");
        }
    });

    let result = talk(&handle, protocol, state, command).await;

    handle.close();
    _ = driver.await;
    result
}

/// Everything that happens over an open socket, so that closing it is one place
/// rather than one per way out.
async fn talk(
    handle: &ws::Handle,
    mut protocol: ws::Listener<api::Protocol>,
    state: ws::Listener<api::State>,
    command: Command,
) -> Result<Option<String>> {
    handle
        .wait_until_open()
        .await
        .map_err(|error| anyhow!("{error}"))
        .context("Connecting to livemix")?;

    let protocol = tokio::time::timeout(STATE_TIMEOUT, protocol.recv())
        .await
        .context("livemix did not identify its protocol")?
        .ok_or_else(|| anyhow!("The connection closed before livemix identified its protocol"))?
        .map_err(|error| anyhow!("{error}"))?
        .decode_event()
        .map_err(|error| anyhow!("{error}"))?;

    if protocol.version != api::PROTOCOL_VERSION {
        bail!(
            "livemix speaks protocol version {}, but this livemixctl speaks version {}; update one side before sending controls",
            protocol.version,
            api::PROTOCOL_VERSION,
        );
    }

    match command {
        Command::List { kind } => {
            let kind = match kind {
                Some(word) => Some(api::EntityKind::parse(&word).ok_or_else(|| {
                    anyhow!(
                        "{word} is not a kind; use one of {}",
                        api::EntityKind::ALL.map(api::EntityKind::as_str).join(", ")
                    )
                })?),
                None => None,
            };

            let entities = list(handle, None, kind).await?;
            Ok(Some(params::list(&entities)))
        }
        Command::Params { entity } => {
            let entities = list(handle, Some(entity), None).await?;
            Ok(Some(params::params(&entities)))
        }
        Command::Get { address } => {
            let param = read(handle, address).await?;
            Ok(Some(format!("{}\n", param.text)))
        }
        Command::Toggle { address } => {
            let param = write(handle, address, api::ParamChange::Toggle).await?;
            Ok(Some(params::changed(&param)))
        }
        Command::Set {
            target,
            value,
            change,
        } => match (value, change.is_empty()) {
            (Some(value), true) if value.starts_with("--") => {
                bail!("{value} is not an option of set; see livemixctl set --help")
            }
            (Some(value), true) => {
                let param = write(handle, target, api::ParamChange::Set { value }).await?;
                Ok(Some(params::changed(&param)))
            }
            (Some(_), false) => {
                bail!("Give either a value or flags, not both: a value sets one parameter")
            }
            (None, true) => bail!(
                "Nothing to set: give a value, as in `set 'Ch 1/gain' -6`, or one of --gain, --mute, --solo or --balance"
            ),
            (None, false) => {
                let strips = tokio::time::timeout(STATE_TIMEOUT, Strips::collect(state))
                    .await
                    .context("livemix did not finish stating what it is holding")??;

                let selector = Selector::parse(&target);
                let strip = strips.find(&selector)?;
                strip.apply(handle, &change).await?;
                Ok(None)
            }
        },
    }
}

/// The entities a selection names.
async fn list(
    handle: &ws::Handle,
    entity: Option<String>,
    kind: Option<api::EntityKind>,
) -> Result<Vec<api::Entity>> {
    let packet = handle
        .request()
        .body(api::ListEntitiesRequest { entity, kind })
        .send()
        .await
        .map_err(|error| anyhow!("{error}"))?;

    let response = packet
        .decode_response()
        .map_err(|error| anyhow!("{error}"))?;

    if let Some(error) = response.error {
        bail!("{error}");
    }

    Ok(response.entities)
}

/// One parameter, read.
async fn read(handle: &ws::Handle, address: String) -> Result<api::Param> {
    let packet = handle
        .request()
        .body(api::ReadParamRequest { address })
        .send()
        .await
        .map_err(|error| anyhow!("{error}"))?;

    answered(
        packet
            .decode_response()
            .map_err(|error| anyhow!("{error}"))?,
    )
}

/// One parameter, changed.
async fn write(
    handle: &ws::Handle,
    address: String,
    change: api::ParamChange,
) -> Result<api::Param> {
    let packet = handle
        .request()
        .body(api::WriteParamRequest { address, change })
        .send()
        .await
        .map_err(|error| anyhow!("{error}"))?;

    answered(
        packet
            .decode_response()
            .map_err(|error| anyhow!("{error}"))?,
    )
}

fn answered(response: api::ParamResponse) -> Result<api::Param> {
    if let Some(error) = response.error {
        bail!("{error}");
    }

    response
        .param
        .ok_or_else(|| anyhow!("livemix answered with nothing"))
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
    fn solo_is_a_cli_switch_but_solo_safe_is_not() {
        use clap::Parser;

        use clap::CommandFactory;

        assert!(super::Args::try_parse_from(["livemixctl", "set", "main", "--solo"]).is_ok());

        let command = super::Args::command();
        let set = command.find_subcommand("set").expect("there is a set");

        assert!(
            set.get_arguments()
                .all(|arg| arg.get_long() != Some("solo-safe")),
            "solo-safe became a flag"
        );
    }

    /// A value below zero is a value, not a flag.
    #[test]
    fn a_negative_value_is_taken_as_written() {
        use clap::Parser;

        let args = super::Args::try_parse_from(["livemixctl", "set", "Ch 1/gain", "-6"])
            .expect("the arguments parse");

        let super::Command::Set {
            target,
            value,
            change,
        } = args.command
        else {
            panic!("not a set");
        };

        assert_eq!(target, "Ch 1/gain");
        assert_eq!(value.as_deref(), Some("-6"));
        assert!(change.is_empty());
    }

    /// Every subcommand and argument says what it is for in `--help`.
    #[test]
    fn every_command_is_documented() {
        use clap::CommandFactory;

        let command = super::Args::command();

        for sub in command.get_subcommands() {
            assert!(sub.get_about().is_some(), "{} has no help", sub.get_name());

            for arg in sub.get_arguments() {
                assert!(
                    arg.get_help().is_some(),
                    "{} {} has no help",
                    sub.get_name(),
                    arg.get_id()
                );
            }
        }
    }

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

        assert_eq!(websocket_url("http://[::1]:8140"), "ws://[::1]:8140/ws");
    }
}
