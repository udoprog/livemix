//! Naming one control of the mixer, so that both ends can act on it.
//!
//! Here rather than in the browser because a MIDI mapping is a stored address the
//! server has to act on with no browser necessarily connected. An address only a
//! browser could resolve would be a control surface that stops working when you
//! close the page.
//!
//! What stayed behind is everything about drawing one: what a control is worth,
//! what it is called, which widget it wears. This says what a thing is and the
//! surface says what it looks like, which is the split the rest of `api` is on.
//!
//! An address is a value. [`ControlAddress`] is `Encode`/`Decode`, and that is
//! what a request, an event and a stored mapping carry. It was text for a while,
//! on the reasoning that one spelling cannot drift from itself — which had it
//! backwards, the spelling being hand-written in two places that did drift.
//!
//! There is still one text form, because the DOM carries an address as
//! `data-control` and the menu's *copy address* has to put something on a
//! clipboard. That is [`fmt::Display`] and [`FromStr`], built out of the parts'
//! own. `/` splits what from which control of it, and is safe because base64 is
//! URL-safe and a configuration key never holds a slash.

use core::fmt;
use core::str::FromStr;

use musli::{Decode, Encode};

use crate::{
    BusId, ChainHost, ConfigKey, ControlTarget, DcaId, Direction, Endpoints, PluginId, PortId,
    TrackId,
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

/// One identifier, however it is written down.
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
            } => write!(f, "pi:{id}"),
            ControlStrip::Port {
                direction: Direction::Output,
                port: id,
            } => write!(f, "po:{id}"),
            ControlStrip::Send { bus, port } => write!(f, "s:{bus}:{port}"),
            ControlStrip::Bus { bus: id } => write!(f, "b:{id}"),
            ControlStrip::Dca { dca: id } => write!(f, "d:{id}"),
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
            "pi" => ControlStrip::Port {
                direction: Direction::Input,
                port: PortId::new(id(rest).ok_or(ParseControlError)?),
            },
            "po" => ControlStrip::Port {
                direction: Direction::Output,
                port: PortId::new(id(rest).ok_or(ParseControlError)?),
            },
            "b" => ControlStrip::Bus {
                bus: BusId::new(id(rest).ok_or(ParseControlError)?),
            },
            "d" => ControlStrip::Dca {
                dca: DcaId::new(id(rest).ok_or(ParseControlError)?),
            },
            "s" => {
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
///
/// Not a [`ControlAddress::Param`]: what a plugin's parameters are is the
/// plugin's to say, and whether the slot is engaged is the desk's. A parameter
/// named `enabled` would be a plugin able to collide with the switch that
/// bypasses it.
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
    #[musli(Text, name = "safe")]
    SoloSafe,
    #[musli(Text, name = "trim")]
    Trim,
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

impl fmt::Display for StripControl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            StripControl::Gain => f.write_str("gain"),
            StripControl::Mute => f.write_str("mute"),
            StripControl::Solo => f.write_str("solo"),
            StripControl::SoloSafe => f.write_str("safe"),
            StripControl::Trim => f.write_str("trim"),
            StripControl::Balance => f.write_str("bal"),
            StripControl::Polarity { channel } => write!(f, "pol:{channel}"),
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
            "safe" => StripControl::SoloSafe,
            "trim" => StripControl::Trim,
            "bal" => StripControl::Balance,
            "analyze" => StripControl::Analyze,
            "tap" => StripControl::Tap,
            "monitor" => StripControl::Monitor,
            "record" => StripControl::Record,
            other => {
                let channel = other.strip_prefix("pol:").ok_or(ParseControlError)?;
                StripControl::Polarity {
                    channel: channel.parse().map_err(|_| ParseControlError)?,
                }
            }
        })
    }
}

/// One crosspoint of the routing matrix, named so that it can be stored.
///
/// Five of these are an assignment in a [`crate::ChannelMap`]: the crossing is
/// read, flipped and written back through the arithmetic a press goes through.
/// [`RouteAddress::Link`] is the sixth and is a different animal - a crossing
/// with the machine holds a rule over what a device publishes rather than an
/// assignment, so what a press on it means is worked out against a live reading
/// of the graph (see [`crate::crossing`]). It is named the same way regardless,
/// because what a *stored* address has to hold is the same either way: which end
/// out there, which of this desk's ports, and which channel.
///
/// `from` and `to` are which channel of each end, and `None` is the whole of an
/// end that has not been opened out - exactly what the cell under the pointer
/// covers. Kept rather than resolved to channels, so a mapping made on a
/// collapsed strip still means "the whole of it" after the strip is widened.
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
        port: PortId,
        from: Option<usize>,
        to: Option<usize>,
    },
    Tap {
        host: ChainHost,
        plugin: PluginId,
        output: u8,
        port: PortId,
        from: Option<usize>,
        to: Option<usize>,
    },
    /// A crossing between this desk and the machine. `channel` is which channel
    /// of this desk's port, and is counted in `u32` rather than `usize` because
    /// that is what a graph link holds.
    Link {
        row: Endpoints,
        port: PortId,
        channel: Option<u32>,
    },
}

impl RouteAddress {
    /// Which channel of each end this crossing covers.
    #[inline]
    pub fn channels(self) -> (Option<usize>, Option<usize>) {
        match self {
            RouteAddress::Send { from, to, .. }
            | RouteAddress::Deliver { from, to, .. }
            | RouteAddress::Direct { from, to, .. }
            | RouteAddress::Key { from, to, .. }
            | RouteAddress::Tap { from, to, .. } => (from, to),
            // One end is somebody else's hardware and has no channel of its own
            // to name: what is opened out is this desk's port, on the `to` side
            // of the pair for the same reason the matrix draws it there.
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
                port,
                from,
                to,
            } => write!(
                f,
                "key:{}:{plugin}:{port}:{}:{}",
                host_of(host),
                channel_of(from),
                channel_of(to)
            ),
            RouteAddress::Tap {
                host,
                plugin,
                output,
                port,
                from,
                to,
            } => write!(
                f,
                "tap:{}:{plugin}:{output}:{port}:{}:{}",
                host_of(host),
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
        // A host spells itself with a colon in it, so the field count differs by
        // kind rather than being one grammar. Split whole and indexed, which is
        // what keeps that honest: a token too few is a refusal rather than a
        // field read from the wrong place.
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
                let [_, kind, host, plugin, port, from, to] = parts.as_slice() else {
                    return Err(ParseControlError);
                };

                RouteAddress::Key {
                    host: host_from(&format!("{kind}:{host}"))?,
                    plugin: PluginId::new(id(plugin).ok_or(ParseControlError)?),
                    port: PortId::new(id(port).ok_or(ParseControlError)?),
                    from: channel_from(from)?,
                    to: channel_from(to)?,
                }
            }
            "tap" => {
                let [_, kind, host, plugin, output, port, from, to] = parts.as_slice() else {
                    return Err(ParseControlError);
                };

                RouteAddress::Tap {
                    host: host_from(&format!("{kind}:{host}"))?,
                    plugin: PluginId::new(id(plugin).ok_or(ParseControlError)?),
                    output: output.parse().map_err(|_| ParseControlError)?,
                    port: PortId::new(id(port).ok_or(ParseControlError)?),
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
                write!(f, "fx:{}:{plugin}/{key}", host_of(host))
            }
            ControlAddress::Plugin {
                host,
                plugin,
                control,
            } => write!(f, "fxs:{}:{plugin}/{control}", host_of(host)),
            ControlAddress::Track { track, control } => write!(f, "t:{track}/{control}"),
            ControlAddress::Route { route } => write!(f, "r/{route}"),
            ControlAddress::Global { control } => write!(f, "g/{control}"),
        }
    }
}

impl FromStr for ControlAddress {
    type Err = ParseControlError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let (head, tail) = input.split_once('/').ok_or(ParseControlError)?;

        // The two heads with no identifier after them: there is one desk, and a
        // crossing spells the whole of itself in the tail rather than being
        // split across the slash, its own grammar having colons of its own.
        if head == "g" {
            return Ok(ControlAddress::Global {
                control: tail.parse()?,
            });
        }

        if head == "r" {
            return Ok(ControlAddress::Route {
                route: tail.parse()?,
            });
        }

        if let Some(track) = head.strip_prefix("t:") {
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

        let (host, plugin) = head.rsplit_once(':').ok_or(ParseControlError)?;

        Ok(ControlAddress::Param {
            host: host_from(host)?,
            plugin: PluginId::new(id(plugin).ok_or(ParseControlError)?),
            key: tail.parse().map_err(|_| ParseControlError)?,
        })
    }
}

/// A chain host, as the middle of an address. Written by hand rather than by
/// `Display`, because a `ChainHost` prints itself for a person to read and this
/// is being parsed back.
fn host_of(host: ChainHost) -> String {
    match host {
        ChainHost::Port { id } => format!("p:{id}"),
        ChainHost::Bus { id } => format!("b:{id}"),
    }
}

fn host_from(input: &str) -> Result<ChainHost, ParseControlError> {
    let (kind, raw) = input.split_once(':').ok_or(ParseControlError)?;
    let raw = id(raw).ok_or(ParseControlError)?;

    Ok(match kind {
        "p" => ChainHost::Port {
            id: PortId::new(raw),
        },
        "b" => ChainHost::Bus {
            id: BusId::new(raw),
        },
        _ => return Err(ParseControlError),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
            // The same port on the other side of the graph, which is a
            // different address: the identifier alone would be the same word for
            // both, and the surface that stored one has to know which side to
            // draw before the port itself has arrived.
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
            // Every crossing kind, both with an end opened out and with one
            // whole: which channel a cell covers is half of what it names, and
            // a `*` that came back as a `0` would be a mapping quietly narrowed
            // to the first channel of a strip.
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
                    port: PortId::new(9),
                    from: None,
                    to: Some(1),
                },
            },
            // A crossing with the machine, both as a whole device and as one
            // port it publishes.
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
                    port: PortId::new(9),
                    from: Some(1),
                    to: Some(1),
                },
            },
            ControlAddress::Param {
                host: ChainHost::Port { id: PortId::new(2) },
                plugin: PluginId::new(7),
                key: "freq".parse().unwrap(),
            },
            // The deepest key anything has, which is the one that exercises
            // every part of the grammar `ConfigKey` brings with it.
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
            format!("pi:{}/gain", PortId::new(17)),
            "an identifier in an address is not the identifier"
        );
    }

    /// **A surface stored by an older build still reads**, decimal identifiers
    /// and all. An arrangement is somebody's work, and it is not thrown away by
    /// a build that has changed its mind about spelling.
    #[test]
    fn a_decimal_identifier_still_reads() {
        assert_eq!(
            "pi:7/gain".parse(),
            Ok(ControlAddress::Strip {
                strip: ControlStrip::Port {
                    direction: Direction::Input,
                    port: PortId::new(7)
                },
                control: StripControl::Gain
            })
        );

        assert_eq!(
            "s:3:9/mute".parse(),
            Ok(ControlAddress::Strip {
                strip: ControlStrip::Send {
                    bus: BusId::new(3),
                    port: PortId::new(9)
                },
                control: StripControl::Mute
            })
        );

        assert_eq!(
            "fx:p:7:12/mix".parse(),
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
            "pi:1",
            "pi:1/nonesuch",
            "q:1/gain",
            "pi:notanumber/gain",
            // A port with no side to it. There is no such thing here, and
            // guessing at one would be a mapping onto whichever port happened
            // to share the number.
            "p:1/gain",
            "s:1/gain",
            "/gain",
            "g/nonesuch",
            "g:1/midi-panic",
            "fx:p:7:12/nonesuch",
            "fx:x:7:12/mix",
            "fx:p:7/mix",
            "fxs:p:7:12/nonesuch",
            "t:4/nonesuch",
            "t:/arm",
            // A crossing missing an end, missing a channel, or naming a kind
            // this build has no crossing for.
            "r/send:3:9:*",
            "r/send:3:9:*:*:*",
            "r/nonesuch:3:9:*:*",
            "r/key:x:7:12:9:*:*",
            "r/tap:p:7:12:notanumber:9:*:*",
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
