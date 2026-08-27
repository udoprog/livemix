//! Naming one control of the mixer, so that both ends can act on it.
//!
//! # Why this is here rather than in the browser
//!
//! It was in the browser, and the argument for keeping it there was a good one
//! while it held: a control surface's arrangement is stored as opaque JSON, the
//! server never looks inside one, and it is only the *composition* of the
//! identifiers that is a browser concern.
//!
//! MIDI is what ends that. A mapping is a stored address the **server** has to
//! act on, with no browser necessarily connected — a fader moved on a desk has
//! to move the mix whether or not anybody has a tab open. An address only a
//! browser could resolve would be a control surface that stops working when you
//! close the page, which is not a control surface.
//!
//! # What stayed behind
//!
//! Everything about *drawing* one. What a control is worth, what it is called,
//! which widget it wears, what its readout says: all of that is the browser's,
//! and none of it is needed to move a fader. The split is the same one the rest
//! of `api` is on — this says what a thing *is*, and the surface says what it
//! looks like.
//!
//! # An address is a value
//!
//! [`ControlAddress`] is `Encode`/`Decode`, and that is what a request, an event
//! and a stored mapping carry. It was text for a while, on the reasoning that
//! one spelling doing every job cannot drift from itself — which had it exactly
//! backwards, because the spelling was hand-written in two places and the two
//! did drift: one wrote `pi:7` where the other read `p:7`, so every port
//! control's address silently failed to parse on the server.
//!
//! # And the text is how a person reads one
//!
//! There is still one text form, because the DOM carries an address as
//! `data-control` so a right-click can be resolved back to the control under it,
//! and because the menu's *copy address* has to put something on a clipboard.
//! That form is [`fmt::Display`] and [`FromStr`], and it is built out of the
//! parts' own: an identifier prints as the URL-safe base64 this project calls it
//! everywhere a person reads one, and a plugin parameter prints as the
//! [`ConfigKey`] it is.
//!
//! `/` is the splitter between *what* and *which control of it*, and it is safe
//! because none of the parts can contain one: base64 is URL-safe, and a
//! configuration key holds `.`, `[` and `]` and never a slash.

use core::fmt;
use core::str::FromStr;

use musli::{Decode, Encode};

use crate::{BusId, ChainHost, ConfigKey, ControlTarget, DcaId, Direction, PluginId, PortId};

/// Why a control address could not be read.
///
/// Opaque, and there is one of it. Everything that reads an address reads one
/// somebody else wrote down — a stored surface cell, a DOM attribute, a mapping
/// row — and the only useful answer to a spelling this build does not know is to
/// drop the one thing that held it. Nothing branches on *why*, so there is
/// nothing for a kind to tell it.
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
///
/// The URL-safe base64 every identifier in this project prints as, and — for a
/// surface stored by a build that spelled them in decimal — a plain number. A
/// surface arrangement is somebody's work, and a build that has moved on does
/// not get to throw one away.
///
/// Base64 is tried first and decimal only where that fails, which leaves one
/// ambiguity: a decimal identifier of exactly eleven digits is also a valid
/// eleven-character base64 word, and would be read as the number that spells.
/// Identifiers here are random 64-bit numbers, so about one in two hundred
/// million falls in that range — and only one *already written down by an older
/// build* can, since nothing writes decimal any more. A cell that lands on it is
/// a cell that draws as missing, which is the reading a cell naming a removed
/// port already gets.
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
///
/// **Not [`ControlTarget`], and the difference is the direction a port is on.**
/// A `PortId` is unique across both sides of the graph, so a fader does not need
/// the side to be moved, and `ControlTarget` rightly does not carry one. An
/// *address* does, because the surface holding one has to draw the cell before
/// the port it names has necessarily arrived, and one that could not say which
/// side it was on would be a cell dropped from a stored arrangement.
///
/// So this is the addressing type and `ControlTarget` is the acting one, and
/// [`ControlStrip::target`] is the one-way door between them.
/// Internally tagged — `{"type": "port", …}` — with named fields, the way the
/// request types beside it are.
///
/// **It was externally tagged, for a reason recorded here that was wrong, and
/// it was expensive.** It said an
/// internally tagged enum "encodes there and does not read back" through
/// `musli::value`. That is not the rule. Three shapes were measured, and the
/// tag alone does not decide it:
///
/// | | through `musli::value` | through JSON |
/// |---|---|---|
/// | externally tagged, any payload | yes | **no** |
/// | internally tagged, **named** fields | yes | yes |
/// | internally tagged, **tuple** payload | **no** | no |
///
/// So an internally tagged enum reads back perfectly well when its variants
/// carry *named* fields — [`crate::ControlTarget`] is one and has done all
/// along. This shape was chosen to avoid a problem that does not exist, and it
/// is the direct cause of every MIDI mapping lost on restart: the payload nests
/// into an inner object that does not decode back, and the row is dropped.
///
/// The third row is [`StripControl::Polarity`] and it is worse than the bug
/// above. An internally tagged *tuple* variant writes its payload under the
/// numeric key `0` beside the tag — `{"type":"polarity",0:0}` — which does not
/// read back through `musli::value` itself. A polarity mapping never existed
/// even in memory: learning one appeared to work and left nothing behind,
/// before any restart was involved.
///
/// **A variant that carries anything wants named fields and an internal tag.**
/// That is the one combination measured to survive both.
///
/// **Both of those faults are fixed here rather than worked around.** This
/// enum and [`StripControl::Polarity`] carry named fields under an internal
/// tag, which is the one combination in the table that survives both columns,
/// so a type that comes to store one of these directly no longer inherits the
/// bug.
///
/// **The claim above is a test, not a sentence.** `crate::stored` round-trips
/// each of these shapes through `value_of -> to_json -> value_from_json ->
/// decode`, which is what stops the table drifting back into prose. A comment
/// pointing at a test is what would have prevented this whole class: the false
/// one stood for as long as it did because checking it meant reconstructing an
/// argument rather than running something.
///
/// **What is *not* changed is what a mapping stores.** [`crate::MidiMapping`]
/// goes on holding the address as its text, and `Display`/`FromStr` go on
/// emitting exactly what they emitted: every row already written holds text, so
/// reading it back structurally would fail silently, one row at a time, which
/// is the fault this all began with. Re-tagging is a code change with nothing
/// on disk behind it, and it should stay that way.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type", name_all = "kebab-case")]
pub enum ControlStrip {
    Port {
        direction: Direction,
        port: PortId,
    },
    /// One port's send into one bus.
    Send {
        bus: BusId,
        port: PortId,
    },
    Bus {
        bus: BusId,
    },
    Dca {
        dca: DcaId,
    },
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

/// A control of the desk itself, standing on no strip.
///
/// There is one so far, and it earns the variant it costs: a panic is reached
/// for in a hurry, and the whole point of it being an address is that it can be
/// learned onto a physical button — which is where a panic actually wants to be,
/// rather than behind a pointer and a menu.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, name_all = "kebab-case")]
pub enum GlobalControl {
    /// Silence every open MIDI destination and forget what was playing.
    MidiPanic,
}

impl fmt::Display for GlobalControl {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GlobalControl::MidiPanic => f.write_str("midi-panic"),
        }
    }
}

impl FromStr for GlobalControl {
    type Err = ParseControlError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        match input {
            "midi-panic" => Ok(GlobalControl::MidiPanic),
            _ => Err(ParseControlError),
        }
    }
}

/// Which control of a strip, given the strip.
///
/// Split from the strip itself rather than spelled out per strip kind, because
/// every one of these means the same thing on all of them: a mute is a mute
/// whether it is a port's, a send's, a bus's or a DCA's, and it is the *strip*
/// that says which of them it carries at all.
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
    /// One channel's polarity. Only an input port has any.
    ///
    /// **A named field rather than a tuple, and that is a storage fact rather
    /// than a style one.** `StripControl` is internally tagged, and an
    /// internally tagged *tuple* variant writes its payload under the numeric
    /// key `0` beside the tag -- `{"type":"polarity",0:0}` -- which does not
    /// read back through `musli::value` at all, with no JSON in the picture. A
    /// polarity mapping therefore never existed even in memory: learning one
    /// appeared to work and left nothing behind.
    ///
    /// The measured claim lives in `crate::stored`'s tests rather than in this
    /// sentence, which is the point: the shape is checked rather than asserted.
    #[musli(Text, name = "polarity")]
    Polarity { channel: usize },
    #[musli(Text, name = "analyze")]
    Analyze,
    /// Where the meter and the analyzer read. Named for the tap rather than for
    /// the meter, because the bar is a *reading* and this is where it is taken.
    #[musli(Text, name = "tap")]
    Tap,
    #[musli(Text, name = "monitor")]
    Monitor,
    /// Whether this strip is armed for recording. Only a port and a bus have
    /// one: a send is a route rather than a strip, and a DCA carries no signal.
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

/// Every control livemix has, named so that it survives storage and a socket.
///
/// `Copy`, and everything in it is: an address is carried by callbacks, held in
/// cells and compared inside a redraw check, and none of those want an
/// allocation. That is also why a plugin parameter's key is a [`ConfigKey`] and
/// not a `String` — and it would be one anyway, since a `ConfigKey` is already
/// what this project stores a plugin parameter under.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type", name_all = "kebab-case")]
pub enum ControlAddress {
    /// One control of one strip.
    Strip {
        strip: ControlStrip,
        control: StripControl,
    },
    /// One parameter of one effect.
    ///
    /// The descriptor is deliberately *not* held: which one a key means is a
    /// fact about the plugin's kind, and two plugins share the word `freq` while
    /// meaning different ranges by it. So the key is carried and the descriptor
    /// resolved against the live plugin every read; carrying the descriptor
    /// instead would put a reverb's range on an equalizer's knob the first time
    /// a mapping outlived the plugin it was made from.
    Param {
        host: ChainHost,
        plugin: PluginId,
        key: ConfigKey,
    },
    /// One control of the desk, standing on nothing.
    Global { control: GlobalControl },
}

impl ControlAddress {
    /// The strip this names, where it names one.
    #[inline]
    pub fn target(self) -> Option<ControlTarget> {
        match self {
            ControlAddress::Strip { strip, control: _ } => Some(strip.target()),
            ControlAddress::Param { .. } | ControlAddress::Global { control: _ } => None,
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
            ControlAddress::Global { control } => write!(f, "g/{control}"),
        }
    }
}

impl FromStr for ControlAddress {
    type Err = ParseControlError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let (head, tail) = input.split_once('/').ok_or(ParseControlError)?;

        // The desk itself, which is the one head with no identifier after it —
        // there being only one desk.
        if head == "g" {
            return Ok(ControlAddress::Global {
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
        ] {
            assert_eq!(
                text.parse::<ControlAddress>(),
                Err(ParseControlError),
                "{text} was read as an address"
            );
        }
    }
}
