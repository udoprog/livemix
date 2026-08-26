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
//! # The token
//!
//! [`ControlAddress::to_token`] is the one spelling. It is what a stored surface
//! cell holds, what a stored MIDI mapping holds, what the right-click menu
//! copies, and what rides the DOM as `data-control` so a press can be resolved
//! back to the control under it. One word doing four jobs, because four
//! spellings of one control is three of them drifting.
//!
//! Colon-separated, raw decimal identifiers, and a single `/` between *what* and
//! *which control of it*. Raw decimal because this is a storage format, and one
//! that reads back as a number can be checked by eye against the tables the
//! controls came from. `/` is safe as the splitter because a parameter key may
//! hold `.`, `[` and `]` but never `/`, and it is the tail — so one `split_once`
//! is enough however the key is spelled.

use core::fmt;

use musli::{Decode, Encode};

use crate::{BusId, ChainHost, ControlTarget, DcaId, Direction, PluginId, PortId};

/// The strip an address names, as the *token* spells one.
///
/// **Not [`ControlTarget`], and the difference is the direction a port is on.**
/// A `PortId` is unique across both sides of the graph, so a fader does not need
/// the side to be moved, and `ControlTarget` rightly does not carry one. A
/// *token* does, because a token has to read back into an address without asking
/// the model anything — the surface holding one has to draw the cell before the
/// port it names has necessarily arrived, and one that could not say which side
/// it was on would be a cell dropped from a stored arrangement.
///
/// So this is the addressing type and `ControlTarget` is the acting one, and
/// [`ControlStrip::target`] is the one-way door between them. It is also what
/// keeps the browser's copy of this codec spelling the same words: the surface's
/// own strip type carries the direction, and a mapping learned in a browser and
/// acted on by the server is one token crossing between the two.
/// Not `Encode`/`Decode`, for the reason [`ControlAddress`] is not: the token is
/// this type's wire and storage form, and a second encoding beside it would be
/// a second spelling to keep in step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ControlStrip {
    Port(Direction, PortId),
    /// One port's send into one bus.
    Send(BusId, PortId),
    Bus(BusId),
    Dca(DcaId),
}

impl ControlStrip {
    /// What the mixer knows this strip as.
    #[inline]
    pub fn target(self) -> ControlTarget {
        match self {
            ControlStrip::Port(_, id) => ControlTarget::Port { id },
            ControlStrip::Send(bus, port) => ControlTarget::BusInput { bus, port },
            ControlStrip::Bus(id) => ControlTarget::Bus { id },
            ControlStrip::Dca(id) => ControlTarget::Dca { id },
        }
    }

    /// The head of a token, before the `/`.
    pub fn to_token(self) -> String {
        match self {
            ControlStrip::Port(Direction::Input, id) => format!("pi:{}", id.get()),
            ControlStrip::Port(Direction::Output, id) => format!("po:{}", id.get()),
            ControlStrip::Send(bus, port) => format!("s:{}:{}", bus.get(), port.get()),
            ControlStrip::Bus(id) => format!("b:{}", id.get()),
            ControlStrip::Dca(id) => format!("d:{}", id.get()),
        }
    }

    pub fn from_token(token: &str) -> Option<Self> {
        let (kind, rest) = token.split_once(':')?;

        Some(match kind {
            "pi" => ControlStrip::Port(Direction::Input, PortId::new(rest.parse().ok()?)),
            "po" => ControlStrip::Port(Direction::Output, PortId::new(rest.parse().ok()?)),
            "b" => ControlStrip::Bus(BusId::new(rest.parse().ok()?)),
            "d" => ControlStrip::Dca(DcaId::new(rest.parse().ok()?)),
            "s" => {
                let (bus, port) = rest.split_once(':')?;

                ControlStrip::Send(
                    BusId::new(bus.parse().ok()?),
                    PortId::new(port.parse().ok()?),
                )
            }
            _ => return None,
        })
    }
}

/// A control of the desk itself, standing on no strip.
///
/// There is one so far, and it earns the variant it costs: a panic is reached
/// for in a hurry, and the whole point of it being an address is that it can be
/// learned onto a physical button — which is where a panic actually wants to be,
/// rather than behind a pointer and a menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GlobalControl {
    /// Silence every open MIDI destination and forget what was playing.
    MidiPanic,
}

impl GlobalControl {
    /// The tail of a token, after the `/`.
    pub fn to_token(self) -> &'static str {
        match self {
            GlobalControl::MidiPanic => "midi-panic",
        }
    }

    pub fn from_token(token: &str) -> Option<Self> {
        Some(match token {
            "midi-panic" => GlobalControl::MidiPanic,
            _ => return None,
        })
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
    #[musli(Text, name = "polarity")]
    Polarity(usize),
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

impl StripControl {
    /// The tail of a token, after the `/`.
    pub fn to_token(self) -> String {
        match self {
            StripControl::Gain => "gain".to_owned(),
            StripControl::Mute => "mute".to_owned(),
            StripControl::Solo => "solo".to_owned(),
            StripControl::SoloSafe => "safe".to_owned(),
            StripControl::Trim => "trim".to_owned(),
            StripControl::Balance => "bal".to_owned(),
            StripControl::Polarity(channel) => format!("pol:{channel}"),
            StripControl::Analyze => "analyze".to_owned(),
            StripControl::Tap => "tap".to_owned(),
            StripControl::Monitor => "monitor".to_owned(),
            StripControl::Record => "record".to_owned(),
        }
    }

    /// A tail this build has no control for answers `None`, and whatever held
    /// the token is dropped rather than the whole arrangement being refused: a
    /// control added later must not make an older build throw away a surface.
    pub fn from_token(token: &str) -> Option<Self> {
        Some(match token {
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
                let channel = other.strip_prefix("pol:")?.parse().ok()?;
                StripControl::Polarity(channel)
            }
        })
    }
}

/// Every control livemix has, named so that it survives storage.
///
/// **Built on [`ControlTarget`]**, which is what the mixer already names a
/// fader by, rather than on the surface's own notion of a strip. Those are not
/// the same set and should not be: a bus's destination and a direct out are
/// *strips on a surface* but not controls of their own — what either rides is
/// the fader at the far end of it, which is a `ControlTarget` like any other. An
/// address built on the drawing would have carried the difference between a
/// route seen from one end and the same route seen from the other into a stored
/// mapping, where it means nothing at all.
///
/// `Copy`, which is why a parameter key is an interned `&'static str` rather
/// than a `String`: an address is carried by callbacks, held in cells and
/// compared inside a redraw check, and none of those want an allocation.
/// **Not `Encode`/`Decode`, on purpose.** The token above is this type's wire
/// and storage form — it is what a surface cell holds, what a MIDI mapping
/// holds, and what crosses the socket — so a second encoding would be a second
/// spelling, which is the one thing the token exists to prevent. It also could
/// not be derived: the interned parameter key is `&'static str`, which a
/// borrowing decode has nowhere to borrow from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ControlAddress {
    /// One control of one strip.
    Strip(ControlStrip, StripControl),
    /// One parameter of one effect.
    ///
    /// The descriptor is deliberately *not* held: which one a key means is a
    /// fact about the plugin's kind, and two plugins share the word `freq` while
    /// meaning different ranges by it. So the key is carried and the descriptor
    /// resolved against the live plugin every read; carrying the descriptor
    /// instead would put a reverb's range on an equalizer's knob the first time
    /// a mapping outlived the plugin it was made from.
    Param(ChainHost, PluginId, &'static str),
    /// One control of the desk, standing on nothing.
    Global(GlobalControl),
}

impl ControlAddress {
    /// The one spelling of this address; see the module docs for its jobs.
    pub fn to_token(self) -> String {
        match self {
            ControlAddress::Strip(strip, control) => {
                format!("{}/{}", strip.to_token(), control.to_token())
            }
            ControlAddress::Param(host, plugin, key) => {
                format!("fx:{}:{}/{key}", host_token(host), plugin.get())
            }
            ControlAddress::Global(control) => format!("g/{}", control.to_token()),
        }
    }

    /// A token this build cannot read answers `None`, and whatever held it is
    /// dropped rather than the whole arrangement being refused.
    ///
    /// `keys` is asked to intern a parameter name, because an address is `Copy`
    /// and so cannot own one. A caller with no table of keys — the server, which
    /// stores mappings but never resolves a parameter's descriptor — passes one
    /// that answers `None`, and a parameter address simply does not parse there.
    pub fn from_token(token: &str, keys: impl Fn(&str) -> Option<&'static str>) -> Option<Self> {
        let (head, tail) = token.split_once('/')?;

        // The desk itself, which is the one head with no identifier after it —
        // there being only one desk.
        if head == "g" {
            return Some(ControlAddress::Global(GlobalControl::from_token(tail)?));
        }

        let Some(head) = head.strip_prefix("fx:") else {
            return Some(ControlAddress::Strip(
                ControlStrip::from_token(head)?,
                StripControl::from_token(tail)?,
            ));
        };

        let (host, plugin) = head.rsplit_once(':')?;

        Some(ControlAddress::Param(
            host_from_token(host)?,
            PluginId::new(plugin.parse().ok()?),
            keys(tail)?,
        ))
    }

    /// The strip this names, where it names one.
    #[inline]
    pub fn target(self) -> Option<ControlTarget> {
        match self {
            ControlAddress::Strip(strip, _) => Some(strip.target()),
            ControlAddress::Param(..) | ControlAddress::Global(_) => None,
        }
    }
}

impl fmt::Display for ControlAddress {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_token())
    }
}

fn host_token(host: ChainHost) -> String {
    match host {
        ChainHost::Port { id } => format!("p:{}", id.get()),
        ChainHost::Bus { id } => format!("b:{}", id.get()),
    }
}

fn host_from_token(token: &str) -> Option<ChainHost> {
    let (kind, id) = token.split_once(':')?;

    Some(match kind {
        "p" => ChainHost::Port {
            id: PortId::new(id.parse().ok()?),
        },
        "b" => ChainHost::Bus {
            id: BusId::new(id.parse().ok()?),
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No parameter keys, which is what the server passes: it stores a mapping
    /// and never resolves a plugin descriptor.
    fn no_keys(_: &str) -> Option<&'static str> {
        None
    }

    /// **Every address round-trips through its token.** The token is what a
    /// stored surface cell and a stored MIDI mapping both hold, so one that did
    /// not come back is an arrangement silently losing controls on load.
    #[test]
    fn an_address_round_trips_through_its_token() {
        let cases = [
            ControlAddress::Strip(
                ControlStrip::Port(Direction::Input, PortId::new(17)),
                StripControl::Gain,
            ),
            // The same port on the other side of the graph, which is a
            // different token: the identifier alone would be the same word for
            // both, and the surface that stored one has to know which side to
            // draw before the port itself has arrived.
            ControlAddress::Strip(
                ControlStrip::Port(Direction::Output, PortId::new(17)),
                StripControl::Gain,
            ),
            ControlAddress::Strip(
                ControlStrip::Send(BusId::new(3), PortId::new(9)),
                StripControl::Mute,
            ),
            ControlAddress::Strip(ControlStrip::Bus(BusId::new(2)), StripControl::Record),
            ControlAddress::Strip(ControlStrip::Dca(DcaId::new(5)), StripControl::Solo),
            ControlAddress::Strip(
                ControlStrip::Port(Direction::Input, PortId::new(1)),
                StripControl::Polarity(1),
            ),
            ControlAddress::Global(GlobalControl::MidiPanic),
        ];

        for address in cases {
            let token = address.to_token();

            assert_eq!(
                ControlAddress::from_token(&token, no_keys),
                Some(address),
                "{token} did not come back as what it was written from"
            );
        }
    }

    /// **A send and a bus are told apart by their tokens**, which is the pair
    /// most easily confused: both name a bus, and one of them also names the
    /// port feeding it.
    #[test]
    fn a_send_is_not_the_bus_it_feeds() {
        let bus = ControlAddress::Strip(ControlStrip::Bus(BusId::new(4)), StripControl::Gain);

        let send = ControlAddress::Strip(
            ControlStrip::Send(BusId::new(4), PortId::new(4)),
            StripControl::Gain,
        );

        assert_ne!(bus.to_token(), send.to_token());
        assert_eq!(
            ControlAddress::from_token(&send.to_token(), no_keys),
            Some(send)
        );
    }

    /// A token this build cannot read is dropped rather than guessed at.
    #[test]
    fn an_unreadable_token_is_dropped() {
        for token in [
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
        ] {
            assert_eq!(
                ControlAddress::from_token(token, no_keys),
                None,
                "{token} was read as an address"
            );
        }
    }

    /// **A parameter needs a key table, and the server has none.** It stores a
    /// mapping naming a plugin parameter and never resolves one, so the address
    /// simply does not parse there — which is the honest answer, rather than an
    /// address carrying a key nothing can look up.
    #[test]
    fn a_parameter_address_needs_somewhere_to_intern_its_key() {
        let address = ControlAddress::Param(
            ChainHost::Port { id: PortId::new(2) },
            PluginId::new(7),
            "freq",
        );

        let token = address.to_token();

        assert_eq!(ControlAddress::from_token(&token, no_keys), None);

        assert_eq!(
            ControlAddress::from_token(&token, |key| (key == "freq").then_some("freq")),
            Some(address)
        );
    }
}
