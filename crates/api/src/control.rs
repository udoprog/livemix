//! Naming one control of the mixer, so that both ends can act on it.

use core::fmt;
use core::str::FromStr;

use musli::{Decode, Encode};

use crate::{
    BusId, ChainHost, ConfigKey, ControlTarget, DcaId, Direction, Endpoints, PluginId, PortId,
    TapTarget, TrackId,
};

/// Why a control address could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseControlError;

impl fmt::Display for ParseControlError {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a control address")
    }
}

impl core::error::Error for ParseControlError {}

/// One identifier, base64 or decimal. Decimal is there to be typed: a base64 id
/// is eleven characters nobody can read back.
fn id(input: &str) -> Option<u64> {
    use base64::Engine as _;

    let mut bytes = [0u8; 8];

    let written = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode_slice(input.as_bytes(), &mut bytes)
        .unwrap_or(0);

    if written == bytes.len() {
        return Some(u64::from_be_bytes(bytes));
    }

    input.parse().ok()
}

/// The strip an address names.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type", name_all = "kebab-case")]
pub enum ControlStrip {
    Port { direction: Direction, port: PortId },
    Send { bus: BusId, port: PortId },
    Bus { bus: BusId },
    Dca { dca: DcaId },
}

impl ControlStrip {
    /// What the mixer knows this strip as.
    #[inline]
    pub fn target(self) -> ControlTarget {
        match self {
            ControlStrip::Port {
                direction: _,
                port: id,
            } => ControlTarget::Port { id },
            ControlStrip::Send { bus, port } => ControlTarget::BusInput { bus, port },
            ControlStrip::Bus { bus: id } => ControlTarget::Bus { id },
            ControlStrip::Dca { dca: id } => ControlTarget::Dca { id },
        }
    }
}

impl fmt::Display for ControlStrip {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            ControlStrip::Port {
                direction: Direction::Input,
                port: id,
            } => write!(f, "in:{id}"),
            ControlStrip::Port {
                direction: Direction::Output,
                port: id,
            } => write!(f, "out:{id}"),
            ControlStrip::Send { bus, port } => write!(f, "send:{bus}:{port}"),
            ControlStrip::Bus { bus: id } => write!(f, "bus:{id}"),
            ControlStrip::Dca { dca: id } => write!(f, "dca:{id}"),
        }
    }
}

impl FromStr for ControlStrip {
    type Err = ParseControlError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let Some((kind, rest)) = input.split_once(':') else {
            return Err(ParseControlError);
        };

        let strip = match kind {
            "in" => ControlStrip::Port {
                direction: Direction::Input,
                port: PortId::new(id(rest).ok_or(ParseControlError)?),
            },
            "out" => ControlStrip::Port {
                direction: Direction::Output,
                port: PortId::new(id(rest).ok_or(ParseControlError)?),
            },
            "bus" => ControlStrip::Bus {
                bus: BusId::new(id(rest).ok_or(ParseControlError)?),
            },
            "dca" => ControlStrip::Dca {
                dca: DcaId::new(id(rest).ok_or(ParseControlError)?),
            },
            "send" => {
                let (bus, port) = rest.split_once(':').ok_or(ParseControlError)?;

                ControlStrip::Send {
                    bus: BusId::new(id(bus).ok_or(ParseControlError)?),
                    port: PortId::new(id(port).ok_or(ParseControlError)?),
                }
            }
            _ => return Err(ParseControlError),
        };

        Ok(strip)
    }
}

/// A control of the desk itself, standing on no strip. The transport is here
/// rather than on a track because there is one of it: pressing play is a fact
/// about the desk, and a lane's arm is the thing that is per-lane.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, name_all = "kebab-case")]
pub enum GlobalControl {
    MidiPanic,
    Play,
    Stop,
    Record,
    Rewind,
    ReturnOnStop,
}

impl GlobalControl {
    pub const ALL: [GlobalControl; 6] = [
        GlobalControl::MidiPanic,
        GlobalControl::Play,
        GlobalControl::Stop,
        GlobalControl::Record,
        GlobalControl::Rewind,
        GlobalControl::ReturnOnStop,
    ];

    /// The word this is written down and parsed as.
    pub fn short(self) -> &'static str {
        match self {
            GlobalControl::MidiPanic => "midi-panic",
            GlobalControl::Play => "play",
            GlobalControl::Stop => "stop",
            GlobalControl::Record => "record",
            GlobalControl::Rewind => "rewind",
            GlobalControl::ReturnOnStop => "return-on-stop",
        }
    }
}

impl fmt::Display for GlobalControl {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.short())
    }
}

impl FromStr for GlobalControl {
    type Err = ParseControlError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        GlobalControl::ALL
            .into_iter()
            .find(|c| c.short() == input)
            .ok_or(ParseControlError)
    }
}

/// Which control of one lane of the track editor.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, name_all = "kebab-case")]
pub enum TrackControl {
    Arm,
    Mute,
    Solo,
    Gain,
}

impl TrackControl {
    pub const ALL: [TrackControl; 4] = [
        TrackControl::Arm,
        TrackControl::Mute,
        TrackControl::Solo,
        TrackControl::Gain,
    ];

    pub fn short(self) -> &'static str {
        match self {
            TrackControl::Arm => "arm",
            TrackControl::Mute => "mute",
            TrackControl::Solo => "solo",
            TrackControl::Gain => "gain",
        }
    }
}

impl fmt::Display for TrackControl {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.short())
    }
}

impl FromStr for TrackControl {
    type Err = ParseControlError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        TrackControl::ALL
            .into_iter()
            .find(|c| c.short() == input)
            .ok_or(ParseControlError)
    }
}

/// Which control of one effect in a chain, the effect being named separately.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, name_all = "kebab-case")]
pub enum PluginControl {
    Enabled,
}

impl PluginControl {
    pub const ALL: [PluginControl; 1] = [PluginControl::Enabled];

    pub fn short(self) -> &'static str {
        match self {
            PluginControl::Enabled => "enabled",
        }
    }
}

impl fmt::Display for PluginControl {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.short())
    }
}

impl FromStr for PluginControl {
    type Err = ParseControlError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        PluginControl::ALL
            .into_iter()
            .find(|c| c.short() == input)
            .ok_or(ParseControlError)
    }
}

/// Which control of a strip, given the strip.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type")]
pub enum StripControl {
    #[musli(Text, name = "gain")]
    Gain,
    #[musli(Text, name = "mute")]
    Mute,
    #[musli(Text, name = "solo")]
    Solo,
    #[musli(Text, name = "trim")]
    Trim,
    #[musli(Text, name = "output-gain")]
    OutputGain,
    #[musli(Text, name = "balance")]
    Balance,
    #[musli(Text, name = "polarity")]
    Polarity { channel: usize },
    #[musli(Text, name = "analyze")]
    Analyze,
    #[musli(Text, name = "tap")]
    Tap,
    #[musli(Text, name = "monitor")]
    Monitor,
    #[musli(Text, name = "record")]
    Record,
}

impl StripControl {
    /// **Every control a strip can carry that needs nothing else said about
    /// it**, in the order a list offers them: what a hand reaches for first,
    /// then the rest.
    pub const ALL: [StripControl; 9] = [
        StripControl::Gain,
        StripControl::Mute,
        StripControl::Solo,
        StripControl::Trim,
        StripControl::OutputGain,
        StripControl::Balance,
        StripControl::Analyze,
        StripControl::Monitor,
        StripControl::Record,
    ];
}

impl fmt::Display for StripControl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            StripControl::Gain => f.write_str("gain"),
            StripControl::Mute => f.write_str("mute"),
            StripControl::Solo => f.write_str("solo"),
            StripControl::Trim => f.write_str("trim"),
            StripControl::OutputGain => f.write_str("output-gain"),
            StripControl::Balance => f.write_str("balance"),
            StripControl::Polarity { channel } => write!(f, "polarity:{channel}"),
            StripControl::Analyze => f.write_str("analyze"),
            StripControl::Tap => f.write_str("tap"),
            StripControl::Monitor => f.write_str("monitor"),
            StripControl::Record => f.write_str("record"),
        }
    }
}

impl FromStr for StripControl {
    type Err = ParseControlError;

    /// A control this build does not have is refused, and whatever held it is
    /// dropped rather than the whole arrangement being: a control added later
    /// must not make an older build throw away a surface.
    fn from_str(input: &str) -> Result<Self, Self::Err> {
        Ok(match input {
            "gain" => StripControl::Gain,
            "mute" => StripControl::Mute,
            "solo" => StripControl::Solo,
            "trim" => StripControl::Trim,
            "output-gain" => StripControl::OutputGain,
            "balance" => StripControl::Balance,
            "analyze" => StripControl::Analyze,
            "tap" => StripControl::Tap,
            "monitor" => StripControl::Monitor,
            "record" => StripControl::Record,
            other => {
                let channel = other.strip_prefix("polarity:").ok_or(ParseControlError)?;
                StripControl::Polarity {
                    channel: channel.parse().map_err(|_| ParseControlError)?,
                }
            }
        })
    }
}

/// One crosspoint of the routing matrix, named so that it can be stored.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type", name_all = "kebab-case")]
pub enum RouteAddress {
    Send {
        bus: BusId,
        port: PortId,
        from: Option<usize>,
        to: Option<usize>,
    },
    Deliver {
        bus: BusId,
        port: PortId,
        from: Option<usize>,
        to: Option<usize>,
    },
    Direct {
        source: PortId,
        port: PortId,
        from: Option<usize>,
        to: Option<usize>,
    },
    Key {
        host: ChainHost,
        plugin: PluginId,
        input: u8,
        port: PortId,
        from: Option<usize>,
        to: Option<usize>,
    },
    Tap {
        host: ChainHost,
        plugin: PluginId,
        output: u8,
        target: TapTarget,
        from: Option<usize>,
        to: Option<usize>,
    },
    /// One of a plugin's own ports against the chain it stands in. The chain is
    /// an end like any other, at the width of the strip hosting it, so `side`
    /// says which of the plugin's two sides the port is on and with it which way
    /// round `from` and `to` run: into the plugin on an input, out of it on an
    /// output.
    Chain {
        host: ChainHost,
        plugin: PluginId,
        side: Direction,
        index: u8,
        from: Option<usize>,
        to: Option<usize>,
    },
    /// One declared output of an earlier plugin feeding an input of a later
    /// one in the same chain: `source` and `output` on the way out, `plugin`
    /// and `input` on the way in.
    Feed {
        host: ChainHost,
        source: PluginId,
        output: u8,
        plugin: PluginId,
        input: u8,
        from: Option<usize>,
        to: Option<usize>,
    },
    Link {
        row: Endpoints,
        port: PortId,
        channel: Option<u32>,
    },
}

/// Why the routing matrix never offers a crossing: it names two ends that
/// exist, but could never carry anything between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteVoid {
    /// A port on the wrong side: a send or key from an output, a delivery,
    /// direct out or tap to an input.
    Side,
    /// A detector keyed from the strip it already reads.
    Key,
    /// A key into an instrument's notes input, which only its chain feeds.
    NotesKey,
    /// An effect routed back to the strip that hosts it.
    Tap,
    /// A bus fed from an effect not on an input strip.
    TapBus,
    /// Audio into an input that takes notes.
    Signal,
    /// An effect feeding itself or one before it.
    FeedBack,
}

impl RouteVoid {
    /// The message the matrix shows on such a cell.
    pub fn key(self) -> &'static str {
        match self {
            RouteVoid::Side => "routing-void-side",
            RouteVoid::Key => "routing-void-key",
            RouteVoid::NotesKey => "routing-void-notes-key",
            RouteVoid::Tap => "routing-void-tap",
            RouteVoid::TapBus => "routing-void-tap-bus",
            RouteVoid::Signal => "routing-void-signal",
            RouteVoid::FeedBack => "routing-void-feed-back",
        }
    }
}

impl fmt::Display for RouteVoid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RouteVoid::Side => "this port routes in the opposite direction",
            RouteVoid::Key => "this detector already reads its own strip",
            RouteVoid::NotesKey => "an instrument's notes come only through its chain",
            RouteVoid::Tap => "routing an effect back to its own strip would feed back",
            RouteVoid::TapBus => "only effects on input strips can feed a bus",
            RouteVoid::Signal => "audio cannot reach an input that takes notes",
            RouteVoid::FeedBack => "an effect can only feed one after it in the same chain",
        })
    }
}

/// What [`RouteAddress::void`] needs to know about the desk. Each answers
/// `None` or `false` for something that is not there, which is left for the
/// lookup of the crossing itself to refuse.
pub trait RouteFacts {
    /// Which side a strip port is on.
    fn direction(&self, port: PortId) -> Option<Direction>;
    /// Where an effect stands in its chain.
    fn order(&self, host: ChainHost, plugin: PluginId) -> Option<u32>;
    /// Whether an effect's input takes notes rather than audio.
    fn notes_input(&self, host: ChainHost, plugin: PluginId, input: u8) -> bool;
}

impl RouteAddress {
    /// **Why the routing matrix never offers this crossing, if it does not.**
    /// The one rule for which assignment crossings exist: the server refuses
    /// to work a void one, and the address listing leaves it out. Crossings
    /// with the machine are judged by `crossing::scope` instead.
    pub fn void(self, facts: &impl RouteFacts) -> Option<RouteVoid> {
        let wrong = |port: PortId, want: Direction| {
            facts
                .direction(port)
                .is_some_and(|direction| direction != want)
        };

        match self {
            RouteAddress::Send { port, .. } => {
                wrong(port, Direction::Input).then_some(RouteVoid::Side)
            }
            RouteAddress::Deliver { port, .. } => {
                wrong(port, Direction::Output).then_some(RouteVoid::Side)
            }
            RouteAddress::Direct { source, port, .. } => (wrong(source, Direction::Input)
                || wrong(port, Direction::Output))
            .then_some(RouteVoid::Side),
            RouteAddress::Key {
                host,
                plugin,
                input,
                port,
                ..
            } => {
                if wrong(port, Direction::Input) {
                    Some(RouteVoid::Side)
                } else if facts.notes_input(host, plugin, input) {
                    Some(RouteVoid::NotesKey)
                } else if host == (ChainHost::Port { id: port }) {
                    Some(RouteVoid::Key)
                } else {
                    None
                }
            }
            RouteAddress::Tap {
                host,
                target: TapTarget::Port { id },
                ..
            } => {
                if wrong(id, Direction::Output) {
                    Some(RouteVoid::Side)
                } else if host == (ChainHost::Port { id }) {
                    Some(RouteVoid::Tap)
                } else {
                    None
                }
            }
            RouteAddress::Tap {
                host,
                target: TapTarget::Bus { .. },
                ..
            } => match host {
                ChainHost::Port { id } if !wrong(id, Direction::Input) => None,
                _ => Some(RouteVoid::TapBus),
            },
            RouteAddress::Chain {
                host,
                plugin,
                side: Direction::Input,
                index,
                ..
            } => facts
                .notes_input(host, plugin, index)
                .then_some(RouteVoid::Signal),
            RouteAddress::Chain { .. } | RouteAddress::Link { .. } => None,
            RouteAddress::Feed {
                host,
                source,
                plugin,
                input,
                ..
            } => {
                let backward = source == plugin
                    || matches!(
                        (facts.order(host, source), facts.order(host, plugin)),
                        (Some(source), Some(plugin)) if source >= plugin
                    );

                if backward {
                    Some(RouteVoid::FeedBack)
                } else if facts.notes_input(host, plugin, input) {
                    Some(RouteVoid::Signal)
                } else {
                    None
                }
            }
        }
    }

    /// Which channel of each end this crossing covers.
    #[inline]
    pub fn channels(self) -> (Option<usize>, Option<usize>) {
        match self {
            RouteAddress::Send { from, to, .. }
            | RouteAddress::Deliver { from, to, .. }
            | RouteAddress::Direct { from, to, .. }
            | RouteAddress::Key { from, to, .. }
            | RouteAddress::Tap { from, to, .. }
            | RouteAddress::Chain { from, to, .. }
            | RouteAddress::Feed { from, to, .. } => (from, to),
            RouteAddress::Link { channel, .. } => (None, channel.map(|c| c as usize)),
        }
    }
}

/// A channel selector as text. `*` is the whole end, which is what a crossing on
/// a strip nobody has opened out covers.
fn channel_of(channel: Option<usize>) -> String {
    match channel {
        Some(channel) => channel.to_string(),
        None => "*".to_owned(),
    }
}

fn channel_from(input: &str) -> Result<Option<usize>, ParseControlError> {
    if input == "*" {
        return Ok(None);
    }

    input.parse().map(Some).map_err(|_| ParseControlError)
}

impl fmt::Display for RouteAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            RouteAddress::Send {
                bus,
                port,
                from,
                to,
            } => write!(
                f,
                "send:{bus}:{port}:{}:{}",
                channel_of(from),
                channel_of(to)
            ),
            RouteAddress::Deliver {
                bus,
                port,
                from,
                to,
            } => write!(
                f,
                "deliver:{bus}:{port}:{}:{}",
                channel_of(from),
                channel_of(to)
            ),
            RouteAddress::Direct {
                source,
                port,
                from,
                to,
            } => write!(
                f,
                "direct:{source}:{port}:{}:{}",
                channel_of(from),
                channel_of(to)
            ),
            RouteAddress::Key {
                host,
                plugin,
                input,
                port,
                from,
                to,
            } => write!(
                f,
                "key:{}:{plugin}:{input}:{port}:{}:{}",
                host_of(host),
                channel_of(from),
                channel_of(to)
            ),
            RouteAddress::Tap {
                host,
                plugin,
                output,
                target,
                from,
                to,
            } => write!(
                f,
                "tap:{}:{plugin}:{output}:{}:{}:{}",
                host_of(host),
                target_of(target),
                channel_of(from),
                channel_of(to)
            ),
            RouteAddress::Feed {
                host,
                source,
                output,
                plugin,
                input,
                from,
                to,
            } => write!(
                f,
                "feed:{}:{source}:{output}:{plugin}:{input}:{}:{}",
                host_of(host),
                channel_of(from),
                channel_of(to)
            ),
            RouteAddress::Chain {
                host,
                plugin,
                side,
                index,
                from,
                to,
            } => write!(
                f,
                "chain:{}:{plugin}:{}:{index}:{}:{}",
                host_of(host),
                side.port_name(),
                channel_of(from),
                channel_of(to)
            ),
            RouteAddress::Link { row, port, channel } => write!(
                f,
                "link:{row}:{port}:{}",
                channel_of(channel.map(|c| c as usize))
            ),
        }
    }
}

impl FromStr for RouteAddress {
    type Err = ParseControlError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let parts = input.split(':').collect::<Vec<_>>();

        let two_ends = |parts: &[&str]| -> Result<(u64, u64, Option<usize>, Option<usize>), ParseControlError> {
            let [_, a, b, from, to] = parts else {
                return Err(ParseControlError);
            };

            Ok((
                id(a).ok_or(ParseControlError)?,
                id(b).ok_or(ParseControlError)?,
                channel_from(from)?,
                channel_from(to)?,
            ))
        };

        Ok(match *parts.first().ok_or(ParseControlError)? {
            "send" => {
                let (bus, port, from, to) = two_ends(&parts)?;

                RouteAddress::Send {
                    bus: BusId::new(bus),
                    port: PortId::new(port),
                    from,
                    to,
                }
            }
            "deliver" => {
                let (bus, port, from, to) = two_ends(&parts)?;

                RouteAddress::Deliver {
                    bus: BusId::new(bus),
                    port: PortId::new(port),
                    from,
                    to,
                }
            }
            "direct" => {
                let (source, port, from, to) = two_ends(&parts)?;

                RouteAddress::Direct {
                    source: PortId::new(source),
                    port: PortId::new(port),
                    from,
                    to,
                }
            }
            "key" => {
                let [_, kind, host, plugin, input, port, from, to] = parts.as_slice() else {
                    return Err(ParseControlError);
                };

                RouteAddress::Key {
                    host: host_from(&format!("{kind}:{host}"))?,
                    plugin: PluginId::new(id(plugin).ok_or(ParseControlError)?),
                    input: input.parse().map_err(|_| ParseControlError)?,
                    port: PortId::new(id(port).ok_or(ParseControlError)?),
                    from: channel_from(from)?,
                    to: channel_from(to)?,
                }
            }
            "tap" => {
                let [_, kind, host, plugin, output, to_kind, to_id, from, to] = parts.as_slice()
                else {
                    return Err(ParseControlError);
                };

                RouteAddress::Tap {
                    host: host_from(&format!("{kind}:{host}"))?,
                    plugin: PluginId::new(id(plugin).ok_or(ParseControlError)?),
                    output: output.parse().map_err(|_| ParseControlError)?,
                    target: target_from(&format!("{to_kind}:{to_id}"))?,
                    from: channel_from(from)?,
                    to: channel_from(to)?,
                }
            }
            "feed" => {
                let [_, kind, host, source, output, plugin, input, from, to] = parts.as_slice()
                else {
                    return Err(ParseControlError);
                };

                RouteAddress::Feed {
                    host: host_from(&format!("{kind}:{host}"))?,
                    source: PluginId::new(id(source).ok_or(ParseControlError)?),
                    output: output.parse().map_err(|_| ParseControlError)?,
                    plugin: PluginId::new(id(plugin).ok_or(ParseControlError)?),
                    input: input.parse().map_err(|_| ParseControlError)?,
                    from: channel_from(from)?,
                    to: channel_from(to)?,
                }
            }
            "chain" => {
                let [_, kind, host, plugin, side, index, from, to] = parts.as_slice() else {
                    return Err(ParseControlError);
                };

                RouteAddress::Chain {
                    host: host_from(&format!("{kind}:{host}"))?,
                    plugin: PluginId::new(id(plugin).ok_or(ParseControlError)?),
                    side: match *side {
                        "input" => Direction::Input,
                        "output" => Direction::Output,
                        _ => return Err(ParseControlError),
                    },
                    index: index.parse().map_err(|_| ParseControlError)?,
                    from: channel_from(from)?,
                    to: channel_from(to)?,
                }
            }
            "link" => {
                let [_, kind, row, port, channel] = parts.as_slice() else {
                    return Err(ParseControlError);
                };

                RouteAddress::Link {
                    row: format!("{kind}:{row}").parse()?,
                    port: PortId::new(id(port).ok_or(ParseControlError)?),
                    channel: channel_from(channel)?
                        .map(u32::try_from)
                        .transpose()
                        .map_err(|_| ParseControlError)?,
                }
            }
            _ => return Err(ParseControlError),
        })
    }
}

/// Every control livemix has, named so that it survives storage and a socket.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type", name_all = "kebab-case")]
pub enum ControlAddress {
    Strip {
        strip: ControlStrip,
        control: StripControl,
    },
    Param {
        host: ChainHost,
        plugin: PluginId,
        key: ConfigKey,
    },
    Plugin {
        host: ChainHost,
        plugin: PluginId,
        control: PluginControl,
    },
    Track {
        track: TrackId,
        control: TrackControl,
    },
    Route {
        route: RouteAddress,
    },
    Global {
        control: GlobalControl,
    },
}

impl ControlAddress {
    /// The strip this names, where it names one.
    #[inline]
    pub fn target(self) -> Option<ControlTarget> {
        match self {
            ControlAddress::Strip { strip, control: _ } => Some(strip.target()),
            ControlAddress::Param { .. }
            | ControlAddress::Plugin { .. }
            | ControlAddress::Track { .. }
            | ControlAddress::Route { .. }
            | ControlAddress::Global { control: _ } => None,
        }
    }
}

impl fmt::Display for ControlAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            ControlAddress::Strip { strip, control } => write!(f, "{strip}/{control}"),
            ControlAddress::Param { host, plugin, key } => {
                write!(f, "{}/{key}", ControlAddress::effect_head(host, plugin))
            }
            ControlAddress::Plugin {
                host,
                plugin,
                control,
            } => write!(f, "fxs:{}:{plugin}/{control}", host_of(host)),
            ControlAddress::Track { track, control } => write!(f, "track:{track}/{control}"),
            ControlAddress::Route { route } => write!(f, "route/{route}"),
            ControlAddress::Global { control } => write!(f, "global/{control}"),
        }
    }
}

impl FromStr for ControlAddress {
    type Err = ParseControlError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let (head, tail) = input.split_once('/').ok_or(ParseControlError)?;

        if head == "global" {
            return Ok(ControlAddress::Global {
                control: tail.parse()?,
            });
        }

        if head == "route" {
            return Ok(ControlAddress::Route {
                route: tail.parse()?,
            });
        }

        if let Some(track) = head.strip_prefix("track:") {
            return Ok(ControlAddress::Track {
                track: TrackId::new(id(track).ok_or(ParseControlError)?),
                control: tail.parse()?,
            });
        }

        if let Some(head) = head.strip_prefix("fxs:") {
            let (host, plugin) = head.rsplit_once(':').ok_or(ParseControlError)?;

            return Ok(ControlAddress::Plugin {
                host: host_from(host)?,
                plugin: PluginId::new(id(plugin).ok_or(ParseControlError)?),
                control: tail.parse()?,
            });
        }

        let Some(head) = head.strip_prefix("fx:") else {
            return Ok(ControlAddress::Strip {
                strip: head.parse()?,
                control: tail.parse()?,
            });
        };

        let (host, plugin) = effect_from(head)?;

        Ok(ControlAddress::Param {
            host,
            plugin,
            key: tail.parse().map_err(|_| ParseControlError)?,
        })
    }
}

impl ControlAddress {
    /// The part of a parameter's address before the `/`, which names the
    /// effect and nothing more. What the address field writes once an effect
    /// has been picked and its parameter has not.
    pub fn effect_head(host: ChainHost, plugin: PluginId) -> String {
        format!("fx:{}:{plugin}", host_of(host))
    }

    /// The effect a parameter address names, read from the part before its
    /// `/`. The inverse of [`Self::effect_head`].
    pub fn parse_effect_head(head: &str) -> Result<(ChainHost, PluginId), ParseControlError> {
        effect_from(head.strip_prefix("fx:").ok_or(ParseControlError)?)
    }
}

fn effect_from(input: &str) -> Result<(ChainHost, PluginId), ParseControlError> {
    let (host, plugin) = input.rsplit_once(':').ok_or(ParseControlError)?;
    Ok((
        host_from(host)?,
        PluginId::new(id(plugin).ok_or(ParseControlError)?),
    ))
}

/// A chain host, as the middle of an address. Written by hand rather than by
/// `Display`, because a `ChainHost` prints itself for a person to read and this
/// is being parsed back.
fn host_of(host: ChainHost) -> String {
    match host {
        ChainHost::Port { id } => format!("port:{id}"),
        ChainHost::Bus { id } => format!("bus:{id}"),
    }
}

/// A tap's destination, as the middle of an address. Shaped like [`host_of`] and
/// for the same reason: it is being parsed back rather than read.
fn target_of(target: TapTarget) -> String {
    match target {
        TapTarget::Port { id } => format!("port:{id}"),
        TapTarget::Bus { id } => format!("bus:{id}"),
    }
}

fn target_from(input: &str) -> Result<TapTarget, ParseControlError> {
    let (kind, raw) = input.split_once(':').ok_or(ParseControlError)?;
    let raw = id(raw).ok_or(ParseControlError)?;

    Ok(match kind {
        "port" => TapTarget::Port {
            id: PortId::new(raw),
        },
        "bus" => TapTarget::Bus {
            id: BusId::new(raw),
        },
        _ => return Err(ParseControlError),
    })
}

fn host_from(input: &str) -> Result<ChainHost, ParseControlError> {
    let (kind, raw) = input.split_once(':').ok_or(ParseControlError)?;
    let raw = id(raw).ok_or(ParseControlError)?;

    Ok(match kind {
        "port" => ChainHost::Port {
            id: PortId::new(raw),
        },
        "bus" => ChainHost::Bus {
            id: BusId::new(raw),
        },
        _ => return Err(ParseControlError),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_safe_has_no_control_address_or_wire_variant() {
        for strip in ["in:1", "out:1", "bus:1", "dca:1", "send:1:2"] {
            assert!(
                format!("{strip}/solo-safe")
                    .parse::<ControlAddress>()
                    .is_err()
            );
        }
        assert!("solo-safe".parse::<StripControl>().is_err());
        assert!(musli::json::from_str::<StripControl>(r#""safe""#).is_err());
        assert!(musli::json::from_str::<StripControl>(r#""solo-safe""#).is_err());
    }

    /// **Every address round-trips through its text.** That text is what a
    /// stored surface cell holds and what the DOM carries, so one that did not
    /// come back is an arrangement silently losing controls on load.
    #[test]
    fn an_address_round_trips_through_its_text() {
        let cases = [
            ControlAddress::Strip {
                strip: ControlStrip::Port {
                    direction: Direction::Input,
                    port: PortId::new(17),
                },
                control: StripControl::Gain,
            },
            ControlAddress::Strip {
                strip: ControlStrip::Port {
                    direction: Direction::Output,
                    port: PortId::new(17),
                },
                control: StripControl::Gain,
            },
            ControlAddress::Strip {
                strip: ControlStrip::Send {
                    bus: BusId::new(3),
                    port: PortId::new(9),
                },
                control: StripControl::Mute,
            },
            ControlAddress::Strip {
                strip: ControlStrip::Bus { bus: BusId::new(2) },
                control: StripControl::Record,
            },
            ControlAddress::Strip {
                strip: ControlStrip::Dca { dca: DcaId::new(5) },
                control: StripControl::Solo,
            },
            ControlAddress::Strip {
                strip: ControlStrip::Port {
                    direction: Direction::Input,
                    port: PortId::new(1),
                },
                control: StripControl::Polarity { channel: 1 },
            },
            ControlAddress::Global {
                control: GlobalControl::MidiPanic,
            },
            ControlAddress::Global {
                control: GlobalControl::ReturnOnStop,
            },
            ControlAddress::Track {
                track: TrackId::new(4),
                control: TrackControl::Arm,
            },
            ControlAddress::Plugin {
                host: ChainHost::Bus { id: BusId::new(2) },
                plugin: PluginId::new(7),
                control: PluginControl::Enabled,
            },
            ControlAddress::Route {
                route: RouteAddress::Send {
                    bus: BusId::new(3),
                    port: PortId::new(9),
                    from: None,
                    to: None,
                },
            },
            ControlAddress::Route {
                route: RouteAddress::Deliver {
                    bus: BusId::new(3),
                    port: PortId::new(9),
                    from: Some(1),
                    to: Some(0),
                },
            },
            ControlAddress::Route {
                route: RouteAddress::Direct {
                    source: PortId::new(4),
                    port: PortId::new(5),
                    from: Some(0),
                    to: None,
                },
            },
            ControlAddress::Route {
                route: RouteAddress::Key {
                    host: ChainHost::Port { id: PortId::new(2) },
                    plugin: PluginId::new(7),
                    input: 1,
                    port: PortId::new(9),
                    from: None,
                    to: Some(1),
                },
            },
            ControlAddress::Route {
                route: RouteAddress::Link {
                    row: Endpoints::Node {
                        id: crate::GlobalId::new(42),
                    },
                    port: PortId::new(9),
                    channel: None,
                },
            },
            ControlAddress::Route {
                route: RouteAddress::Link {
                    row: Endpoints::Port {
                        id: crate::GlobalId::new(43),
                    },
                    port: PortId::new(9),
                    channel: Some(1),
                },
            },
            ControlAddress::Route {
                route: RouteAddress::Tap {
                    host: ChainHost::Bus { id: BusId::new(2) },
                    plugin: PluginId::new(7),
                    output: 1,
                    target: TapTarget::Port { id: PortId::new(9) },
                    from: Some(1),
                    to: Some(1),
                },
            },
            ControlAddress::Route {
                route: RouteAddress::Tap {
                    host: ChainHost::Port { id: PortId::new(3) },
                    plugin: PluginId::new(7),
                    output: 0,
                    target: TapTarget::Bus { id: BusId::new(5) },
                    from: None,
                    to: Some(0),
                },
            },
            ControlAddress::Route {
                route: RouteAddress::Feed {
                    host: ChainHost::Bus { id: BusId::new(4) },
                    source: PluginId::new(6),
                    output: 2,
                    plugin: PluginId::new(7),
                    input: 1,
                    from: Some(1),
                    to: None,
                },
            },
            ControlAddress::Route {
                route: RouteAddress::Chain {
                    host: ChainHost::Port { id: PortId::new(2) },
                    plugin: PluginId::new(7),
                    side: Direction::Input,
                    index: 1,
                    from: Some(0),
                    to: None,
                },
            },
            ControlAddress::Route {
                route: RouteAddress::Chain {
                    host: ChainHost::Bus { id: BusId::new(4) },
                    plugin: PluginId::new(7),
                    side: Direction::Output,
                    index: 2,
                    from: None,
                    to: Some(1),
                },
            },
            ControlAddress::Param {
                host: ChainHost::Port { id: PortId::new(2) },
                plugin: PluginId::new(7),
                key: "freq".parse().unwrap(),
            },
            ControlAddress::Param {
                host: ChainHost::Bus { id: BusId::new(2) },
                plugin: PluginId::new(7),
                key: "band[0].gain".parse().unwrap(),
            },
        ];

        for address in cases {
            let text = address.to_string();

            assert_eq!(
                text.parse(),
                Ok(address),
                "{text} did not come back as what it was written from"
            );
        }
    }

    /// **An effect's own head reads back as the effect**, and is exactly what
    /// its parameters' addresses begin with, so picking an effect and then a
    /// parameter writes the same address as typing it whole.
    #[test]
    fn an_effect_head_round_trips_and_leads_its_parameters() {
        for host in [
            ChainHost::Port { id: PortId::new(2) },
            ChainHost::Bus { id: BusId::new(9) },
        ] {
            let plugin = PluginId::new(7);
            let head = ControlAddress::effect_head(host, plugin);

            assert_eq!(ControlAddress::parse_effect_head(&head), Ok((host, plugin)));

            let param = ControlAddress::Param {
                host,
                plugin,
                key: "threshold".parse().unwrap(),
            };

            assert_eq!(param.to_string(), format!("{head}/threshold"));
        }

        assert_eq!(
            ControlAddress::parse_effect_head("fx:port:7:12"),
            Ok((ChainHost::Port { id: PortId::new(7) }, PluginId::new(12)))
        );

        for text in [
            "",
            "fx:",
            "fx:port:7",
            "fxs:port:7:12",
            "in:7",
            "fx:strip:7:12",
        ] {
            assert!(
                ControlAddress::parse_effect_head(text).is_err(),
                "{text} read as an effect"
            );
        }
    }

    /// **An identifier is spelled the way this project spells one**, which is
    /// the URL-safe base64 it prints as everywhere a person reads one — not a
    /// decimal number this file invented for itself.
    #[test]
    fn an_identifier_is_spelled_as_an_identifier() {
        let address = ControlAddress::Strip {
            strip: ControlStrip::Port {
                direction: Direction::Input,
                port: PortId::new(17),
            },
            control: StripControl::Gain,
        };

        assert_eq!(
            address.to_string(),
            format!("in:{}/gain", PortId::new(17)),
            "an identifier in an address is not the identifier"
        );
    }

    /// **Every word an address is spelled with, written out once.**
    #[test]
    fn an_address_is_spelled_in_words() {
        let round = |text: &str, word: &str| {
            let parsed = text
                .parse::<ControlAddress>()
                .unwrap_or_else(|_| panic!("{text} does not parse"));

            let printed = parsed.to_string();

            assert!(
                printed.starts_with(word),
                "{text} prints as {printed}, which does not begin {word}"
            );

            assert_eq!(
                printed.parse(),
                Ok(parsed),
                "{printed} does not read back as itself"
            );
        };

        for (text, word) in [
            ("in:7/gain", "in:"),
            ("out:7/mute", "out:"),
            ("bus:3/solo", "bus:"),
            ("dca:4/solo", "dca:"),
            ("send:3:9/balance", "send:"),
            ("in:7/polarity:1", "in:"),
            ("track:4/arm", "track:"),
            ("global/play", "global/"),
            ("fx:port:7:12/mix", "fx:port:"),
            ("fx:bus:3:12/mix", "fx:bus:"),
            ("fxs:port:7:12/enabled", "fxs:port:"),
        ] {
            round(text, word);
        }

        for (text, tail) in [
            ("dca:4/solo", "/solo"),
            ("send:3:9/balance", "/balance"),
            ("in:7/polarity:1", "/polarity:1"),
        ] {
            let printed = text.parse::<ControlAddress>().unwrap().to_string();

            assert!(printed.ends_with(tail), "{printed} does not end {tail}");
        }

        for text in [
            "pi:7/gain",
            "po:7/mute",
            "b:3/solo",
            "d:4/safe",
            "s:3:9/bal",
            "in:7/pol:1",
            "t:4/arm",
            "g/play",
            "fx:p:7:12/mix",
        ] {
            assert!(
                text.parse::<ControlAddress>().is_err(),
                "{text} still reads, so the break is not a break"
            );
        }
    }

    /// A decimal identifier reads because an address is typed by hand, not
    /// because an older build wrote one.
    #[test]
    fn a_decimal_identifier_reads_because_it_is_typed() {
        assert_eq!(
            "in:7/gain".parse(),
            Ok(ControlAddress::Strip {
                strip: ControlStrip::Port {
                    direction: Direction::Input,
                    port: PortId::new(7)
                },
                control: StripControl::Gain
            })
        );

        assert_eq!(
            "send:3:9/mute".parse(),
            Ok(ControlAddress::Strip {
                strip: ControlStrip::Send {
                    bus: BusId::new(3),
                    port: PortId::new(9)
                },
                control: StripControl::Mute
            })
        );

        assert_eq!(
            "fx:port:7:12/mix".parse(),
            Ok(ControlAddress::Param {
                host: ChainHost::Port { id: PortId::new(7) },
                plugin: PluginId::new(12),
                key: "mix".parse().unwrap()
            })
        );
    }

    /// **A send and a bus are told apart**, which is the pair most easily
    /// confused: both name a bus, and one of them also names the port feeding
    /// it.
    #[test]
    fn a_send_is_not_the_bus_it_feeds() {
        let bus = ControlAddress::Strip {
            strip: ControlStrip::Bus { bus: BusId::new(4) },
            control: StripControl::Gain,
        };

        let send = ControlAddress::Strip {
            strip: ControlStrip::Send {
                bus: BusId::new(4),
                port: PortId::new(4),
            },
            control: StripControl::Gain,
        };

        assert_ne!(bus.to_string(), send.to_string());
        assert_eq!(send.to_string().parse(), Ok(send));
    }

    /// Text this build cannot read is refused rather than guessed at.
    #[test]
    fn unreadable_text_is_refused() {
        for text in [
            "",
            "in:1",
            "in:1/nonesuch",
            "q:1/gain",
            "in:notanumber/gain",
            "p:1/gain",
            "send:1/gain",
            "/gain",
            "global/nonesuch",
            "g:1/midi-panic",
            "fx:port:7:12/nonesuch",
            "fx:nope:7:12/mix",
            "fx:port:7/mix",
            "fxs:port:7:12/nonesuch",
            "track:4/nonesuch",
            "track:/arm",
            "route/send:3:9:*",
            "route/send:3:9:*:*:*",
            "route/nonesuch:3:9:*:*",
            "route/key:nope:7:12:9:*:*",
            "route/tap:port:7:12:notanumber:9:*:*",
            "r/send:3:9:half:*",
            "r/link:gn:42:9",
            "r/link:gx:42:9:*",
        ] {
            assert_eq!(
                text.parse::<ControlAddress>(),
                Err(ParseControlError),
                "{text} was read as an address"
            );
        }
    }
}
