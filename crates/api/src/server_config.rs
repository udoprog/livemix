//! Where livemix listens, and how a browser is meant to find it there.
//!
//! Like [`GraphConfig`](crate::GraphConfig) and unlike everything else stored as
//! a JSON payload, this is not a preference about how something is drawn: the
//! server acts on it, so it is defined here and both ends read the same
//! envelope out of the `server` config row.
//!
//! **The *address* is applied while livemix runs, and it did not used to be.**
//! This said, for a long time, that it was the one setting that could not be —
//! on the reasoning that moving a listening socket means letting go of the
//! address the browser asking for the move is connected through. That reasoning
//! is wrong, and it is worth saying why, because it is the intuitive answer:
//! **a listening socket is only how a connection was made, not what it is made
//! of.** Closing it does not touch anything already accepted. The browser that
//! asked for the move keeps its websocket, on a socket that was accepted from a
//! listener which no longer exists, and never notices.
//!
//! So the socket is moved underneath the running server and nothing connected is
//! disturbed; see `livemix::web::moving`. What is still true is that an address
//! which cannot be bound leaves livemix on the one it was already serving, and
//! [`ServerEvent::binding`](crate::ServerEvent::binding) is how a client tells
//! that apart from a change that took.
//!
//! [`RestartRequest`](crate::RestartRequest) remains, because
//! [`ServerConfig::satellite`] still needs one: what a browser is *shown* is
//! decided as the process starts.
//!
//! [`ServerConfig::level`] is the other kind and shares the row because it is
//! the same fact about the same process: **it is applied the moment it is
//! written**, and it has to be, because what it is for is reading a run that is
//! already going wrong. A log level that waited for a restart would be a setting
//! whose whole subject the restart throws away.
//!
//! # Nothing stored means a port nobody chose
//!
//! livemix's default is a port the operating system picks, which is what
//! `port: 0` means everywhere sockets are bound and therefore what it means
//! here. That is deliberate and it is not a placeholder: a well-known default
//! port is one that collides with whatever else on the machine picked the same
//! number, and livemix does not need one: the tray icon, the desktop entry and
//! the D-Bus activation all open the UI without anybody having to know the
//! address. Somebody who *does* want to know it stores one, which is the whole
//! of what this setting is for.

use std::fmt;
use std::net::IpAddr;
use std::str::FromStr;

use musli::{Decode, Encode};

use crate::{ConfigField, ConfigKey, ConfigScope, LogLevel, Value, ValueExt, is_default};

/// Bumped only if the shape changes incompatibly; an unrecognized version falls
/// back to the defaults, which for this setting means "wherever the server was
/// told to listen on the command line" rather than an address somebody's stored
/// row was half read as.
const VERSION: u32 = 1;

/// JSON envelope for [`ServerConfig`].
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
    /// Absent is livemix having no opinion, which for this field means deferring
    /// to how the process was launched, exactly as
    /// [`GraphConfig::realtime`](crate::GraphConfig::realtime) does.
    #[musli(default, skip_encoding_if = is_default)]
    bind: Option<Bind>,
    #[musli(default, skip_encoding_if = is_default)]
    satellite: bool,
    /// Absent the same way [`Stored::bind`] is: nobody has said, so `RUST_LOG`
    /// and the default it falls back to stand.
    #[musli(default, skip_encoding_if = is_default)]
    level: Option<LogLevel>,
}

/// Where livemix listens.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    /// The address to listen on, or `None` for however the process was started.
    ///
    /// The third state is a real answer rather than an absence: `--bind` is a
    /// decision made by whoever launches the server, and a machine where livemix
    /// is started by a script that names an address should not have that address
    /// silently replaced by one a browser stored months ago on a different
    /// network.
    ///
    /// Read back through [`ServerEvent::binding`](crate::ServerEvent::binding)
    /// rather than drawn from directly, so a client can tell what is stored from
    /// what is actually in force. **Not through
    /// [`launched`](crate::ServerEvent::launched)**, which was the answer while
    /// this could only be applied at startup and is now merely what the process
    /// began with: comparing against it would call every address pending forever
    /// once one had been moved to.
    pub bind: Option<Bind>,
    /// Whether this machine is a **satellite**: a livemix that carries its
    /// inputs to another one rather than mixing them itself.
    ///
    /// **The same server, pointed at the link.** Not a different binary and not
    /// a different set of features — a satellite that were a build of its own is
    /// a build nobody tests. What it changes is what a browser opening it is
    /// shown: the wiring and the links, and no mixer, because a machine whose
    /// job is to carry has no mix of its own to make.
    ///
    /// Applied at startup and read back through
    /// [`ServerEvent::satellite`](crate::ServerEvent::satellite), for the reason
    /// [`ServerConfig::bind`] is: a client that only knew the stored row could
    /// not tell a setting that has been applied from one that is waiting.
    pub satellite: bool,
    /// How much this server writes down, or `None` for however the process was
    /// started.
    ///
    /// The floor, not a selection: every level also writes everything more
    /// serious than itself, which is what [`LogLevel`]'s ordering is for.
    ///
    /// **`None` is the third state [`ServerConfig::bind`] has, and it means the
    /// same thing**: `RUST_LOG` is a decision made by whoever launched the
    /// process, and a run started with one should not have it silently replaced
    /// by a level a browser stored on some other day. A stored level *does*
    /// overrule it once somebody sets one, exactly as a stored address overrules
    /// `--bind` — what it overrules is the floor, and any `target=level` the
    /// variable also named is an addition that still stands. See
    /// `livemix::logging`.
    ///
    /// Unlike the two above it this is not read back off a `ServerEvent`,
    /// because there is nothing to tell apart: it is in force as soon as it is
    /// written, so the stored row *is* what is running.
    pub level: Option<LogLevel>,
}

impl ServerConfig {
    /// The configuration key these settings are stored under.
    pub const KEY: ConfigKey = ConfigField::Server.key();

    /// The address is the machine's, not one viewer's: everybody connected is
    /// connected *through* it, and moving it moves it for all of them. So is the
    /// level: there is one process writing one log, and two browsers cannot each
    /// have their own answer about what it writes.
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// Read the settings back, or `None` if the payload is not a version this
    /// build understands.
    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        Some(Self {
            bind: stored.bind,
            satellite: stored.satellite,
            level: stored.level,
        })
    }

    pub fn encode(&self) -> Option<Value> {
        crate::value_of(&Stored {
            version: VERSION,
            bind: self.bind.clone(),
            satellite: self.satellite,
            level: self.level,
        })
    }
}

/// One address to listen on: which interface, and which port.
///
/// Kept as the host *as written* rather than as a resolved [`IpAddr`], because
/// what somebody chose is part of what they chose: `localhost` is a statement
/// about staying off the network that survives the machine's idea of which
/// address that is, and it is also what has to be shown back to them.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Bind {
    /// The interface to listen on, as a host name or a literal address, without
    /// the brackets an IPv6 literal wears in text.
    pub host: String,
    /// The port, where [`Bind::RANDOM`] is one the operating system picks.
    pub port: u16,
}

impl Bind {
    /// The host that keeps livemix off the network entirely.
    pub const LOOPBACK: &'static str = "localhost";

    /// The host that puts it on every interface the machine has, which is what
    /// reaching livemix from another machine means.
    pub const ANY: &'static str = "0.0.0.0";

    /// The port meaning "whichever one is free".
    ///
    /// Zero is not a sentinel standing in for something livemix invented: it is
    /// what a zero port means to the operating system, and asking for it is how
    /// every program that does not want a fixed address gets one.
    pub const RANDOM: u16 = 0;

    /// What livemix listens on before anybody has said otherwise.
    pub fn local() -> Self {
        Self {
            host: Self::LOOPBACK.to_owned(),
            port: Self::RANDOM,
        }
    }

    /// Whether this address keeps livemix reachable only from this machine.
    ///
    /// The question a warning hangs off: livemix has no authentication of any
    /// kind, so anything that can reach the address can mix, mute and reconfigure
    /// the audio. A name that is not an address at all is treated as *not* local,
    /// which is the safe way round to be wrong: the alternative is a name that
    /// happens to resolve off-machine going unremarked.
    pub fn is_local(&self) -> bool {
        match self.host.parse::<IpAddr>() {
            Ok(ip) => ip.is_loopback(),
            Err(_) => self.host == Self::LOOPBACK,
        }
    }

    /// Whether the operating system picks the port, in which case nothing can
    /// say in advance where livemix will be after a restart.
    pub fn is_random(&self) -> bool {
        self.port == Self::RANDOM
    }
}

/// The form `--bind` takes and the form a socket address is written in, so that
/// what is stored, what is typed and what is logged are one spelling.
impl fmt::Display for Bind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // An IPv6 literal is bracketed, because the colons in it are otherwise
        // indistinguishable from the one before the port.
        if self.host.contains(':') {
            write!(f, "[{}]:{}", self.host, self.port)
        } else {
            write!(f, "{}:{}", self.host, self.port)
        }
    }
}

/// A host and port could not be read out of a string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseBindError;

impl fmt::Display for ParseBindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not an address of the form host:port")
    }
}

impl core::error::Error for ParseBindError {}

impl FromStr for Bind {
    type Err = ParseBindError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        // The bracketed form is read first and by its brackets, because the
        // rule below (split at the last colon) is exactly wrong for an IPv6
        // literal, whose last colon is inside the address.
        let (host, port) = if let Some(rest) = input.strip_prefix('[') {
            let (host, rest) = rest.split_once(']').ok_or(ParseBindError)?;
            (host, rest.strip_prefix(':').ok_or(ParseBindError)?)
        } else {
            input.rsplit_once(':').ok_or(ParseBindError)?
        };

        if host.is_empty() {
            return Err(ParseBindError);
        }

        Ok(Self {
            host: host.to_owned(),
            port: port.parse().map_err(|_| ParseBindError)?,
        })
    }
}

#[cfg(test)]
mod tests {
    /// A stored payload, as the column holds it. Written out as JSON in these
    /// tests because that is what an older livemix left behind and what this has
    /// to go on reading — a `Stored` built in Rust would only ever test this
    /// build against itself.
    fn stored(json: &str) -> crate::Value {
        crate::value_from_json(json).expect("a payload is JSON")
    }

    use super::{Bind, ParseBindError, ServerConfig, VERSION};
    use crate::LogLevel;

    #[test]
    fn an_address_survives_the_round_trip() {
        let config = ServerConfig {
            bind: Some(Bind {
                host: String::from("0.0.0.0"),
                port: 8140,
            }),
            satellite: true,
            level: Some(LogLevel::Debug),
        };

        let payload = config.encode().unwrap();
        assert_eq!(ServerConfig::decode(&payload), Some(config));
    }

    /// **A level nobody chose is not `Info` written down.** The two read the
    /// same in a log and differently in the row: a run launched with
    /// `RUST_LOG=debug` has to keep writing at debug, and it would not if
    /// storing an address had also stored the level that happened to be showing
    /// in the picker at the time.
    #[test]
    fn a_row_with_no_level_leaves_the_variable_alone() {
        let payload = format!(r#"{{"version":{VERSION},"bind":{{"host":"localhost","port":0}}}}"#);

        assert_eq!(
            ServerConfig::decode(&stored(&payload)).map(|c| c.level),
            Some(None)
        );

        // And the other half of the same rule: saying nothing writes nothing, so
        // the row a default-level server leaves behind has no level in it to be
        // read back as a decision.
        let quiet = ServerConfig {
            level: None,
            ..ServerConfig::default()
        };

        let encoded = crate::ValueExt::to_json(&quiet.encode().unwrap()).unwrap();
        assert!(!encoded.contains("level"), "{encoded}");
    }

    /// Absent has to read as "however the process was started" rather than as an
    /// address of nothing, which is the difference between a row that says
    /// nothing and a row that says livemix listens nowhere.
    #[test]
    fn a_row_with_no_address_has_no_opinion() {
        let payload = format!(r#"{{"version":{VERSION}}}"#);
        assert_eq!(
            ServerConfig::decode(&stored(&payload)),
            Some(ServerConfig {
                bind: None,
                // A machine nobody said was a satellite mixes, which is what
                // livemix is: the other answer would be an upgrade turning a
                // desk into a bridge without anybody asking.
                satellite: false,
                // And one nobody set a level on logs however it was launched,
                // for the same reason: an upgrade must not quietly decide what
                // a run writes down.
                level: None,
            })
        );

        let ahead = format!(r#"{{"version":{}}}"#, VERSION + 1);
        assert_eq!(ServerConfig::decode(&stored(&ahead)), None);
    }

    /// The text form is what `--bind` takes, what is logged and what a settings
    /// page shows, so it has to round trip, including the one case that makes
    /// splitting on a colon wrong.
    #[test]
    fn an_address_round_trips_through_its_text() {
        for text in ["localhost:0", "127.0.0.1:8140", "0.0.0.0:1", "[::1]:8140"] {
            let bind: Bind = text.parse().unwrap();
            assert_eq!(bind.to_string(), text);
        }

        assert_eq!("[::1]:8140".parse::<Bind>().unwrap().host, "::1");
    }

    #[test]
    fn something_that_is_not_an_address_is_refused() {
        for text in ["", "localhost", "localhost:", ":8140", "[::1]8140", "a:b"] {
            assert_eq!(text.parse::<Bind>(), Err(ParseBindError), "{text}");
        }
    }

    /// What the warning about remote access hangs off. Being wrong towards
    /// "this is on the network" is the harmless direction.
    #[test]
    fn only_a_loopback_address_is_local() {
        for host in ["localhost", "127.0.0.1", "127.0.1.1", "::1"] {
            assert!(
                Bind {
                    host: host.to_owned(),
                    port: 0
                }
                .is_local(),
                "{host}"
            );
        }

        for host in ["0.0.0.0", "192.168.1.7", "::", "livemix.example"] {
            assert!(
                !Bind {
                    host: host.to_owned(),
                    port: 0
                }
                .is_local(),
                "{host}"
            );
        }
    }
}
