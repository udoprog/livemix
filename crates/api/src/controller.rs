//! One control surface, as the desk holds it.
//!
//! # Three links, and this is the third
//!
//! An external MIDI port is found by a [`Rule`](crate::Rule); a rule is written
//! on an ordinary MIDI port of the desk; and that port is **connected** to a
//! controller, which is the surface itself. The first two links existed before
//! this did, and between them they could say what a port listens to and nothing
//! about what the thing on the other end *is*.
//!
//! # A port is a control port because a connection says so
//!
//! There is no flag on a port. A port named by no connection is an ordinary
//! MIDI channel, and one named by a connection is a surface's — which is one
//! fact in one place rather than a switch and an association that can disagree.
//!
//! # A surface is not its ports
//!
//! Everything a person says about a surface is said about the whole: what it is
//! called, what colour it is, whether it is shared, where it sits in their own
//! order. Said per port instead, each is repeated as many times as the surface
//! has endpoints and is free to disagree with itself.
//!
//! # The protocol is on the connection, not on the surface
//!
//! Deliberately, and it was chosen knowing what it allows: one controller may
//! hear one port as raw MIDI and another as MCU. So the protocol lives on
//! [`Connection`], and a controller carries none.
//!
//! # Which side a connection is on is not stored
//!
//! It follows from the port's direction — an input is one of the surface's
//! **controls**, an output one of its **feedbacks** — and a port's direction is
//! fixed when it is made. Storing the side as well would be a second answer to
//! a settled question, and the only thing a second answer can do is disagree.

use musli::{Decode, Encode};

use crate::{
    Color, ConfigField, ConfigKey, ConfigScope, ControllerId, PortId, Value, ValueExt, is_default,
};

/// Bumped only if the shape changes incompatibly. An unrecognized version reads
/// as nothing rather than as a half-understood surface, which is the reading
/// every stored row here gets: a controller livemix has misread is one reading
/// a keyboard in a protocol nobody chose.
const VERSION: u32 = 1;

/// What a connection speaks.
///
/// **An open set in shape.** Raw and MCU are what exist; a third has to be a
/// variant and a match arm rather than a redesign, which is why the protocol is
/// named rather than spelled as a flag.
#[derive(Debug, Default, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, name_all = "kebab-case")]
pub enum MidiProtocol {
    /// Notes and controllers as they arrive, matched by whatever mappings name
    /// them. What every connection is until somebody says otherwise.
    #[default]
    Raw,
    /// Mackie Control Universal: a fixed, positional vocabulary rather than a
    /// set of mappings somebody wrote, and a *conversation* rather than a
    /// stream — a surface in this mode expects to be told things.
    Mcu,
}

impl MidiProtocol {
    /// Every one, in the order a menu offers them: what a connection ordinarily
    /// is, and then the one that is a choice.
    pub const ALL: [MidiProtocol; 2] = [MidiProtocol::Raw, MidiProtocol::Mcu];

    /// A short, stable word for it — what a stored row carries and what a
    /// browser test names one by.
    pub fn short(self) -> &'static str {
        match self {
            MidiProtocol::Raw => "raw",
            MidiProtocol::Mcu => "mcu",
        }
    }
}

impl core::fmt::Display for MidiProtocol {
    #[inline]
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.short())
    }
}

impl core::str::FromStr for MidiProtocol {
    type Err = ();

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "raw" => Ok(MidiProtocol::Raw),
            "mcu" => Ok(MidiProtocol::Mcu),
            _ => Err(()),
        }
    }
}

/// One port joined to a controller, and how what crosses it is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Connection {
    /// Which port. Its *direction* is which side of the surface this is; see
    /// this module's own note.
    pub port: PortId,
    pub protocol: MidiProtocol,
}

/// JSON envelope for one connection.
#[derive(Debug, Encode, Decode, PartialEq)]
#[musli(Text, name_all = "kebab-case")]
struct StoredConnection<'de> {
    /// As the text a [`PortId`] prints as, for the reason
    /// [`crate::MidiMapping`] stores its address as text: this column is JSON,
    /// and what survives that leg is what `crate::stored` measures.
    port: Option<&'de str>,
    #[musli(default, skip_encoding_if = is_default)]
    protocol: MidiProtocol,
}

/// JSON envelope for [`Controller`].
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored<'de> {
    version: u32,
    #[musli(default, skip_encoding_if = is_default)]
    name: Option<&'de str>,
    #[musli(default, skip_encoding_if = is_default)]
    color: Color,
    #[musli(default, skip_encoding_if = is_default)]
    text_color: Color,
    /// Where it sits in the user's own order. Their arrangement rather than the
    /// desk's, which is why it is stored rather than derived from anything.
    #[musli(default, skip_encoding_if = is_default)]
    order: u32,
    #[musli(default, skip_encoding_if = is_default)]
    advertise: bool,
    #[musli(default, skip_encoding_if = is_default)]
    connections: Vec<StoredConnection<'de>>,
}

/// One control surface: what it is called, what it looks like, and which of the
/// desk's ports are joined to it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Controller {
    /// What somebody called it, or `None` for one nobody has named — drawn by
    /// what it is joined to instead, the way a port unnamed is drawn by what
    /// the graph calls it.
    pub name: Option<String>,
    /// What it is drawn in, wherever it is named: the controllers page, its row
    /// and column on the routing matrix, the traffic window, its mappings.
    ///
    /// **The controller's own.** A port joined to one keeps its own colour, so
    /// there is no rule about which wins.
    pub color: Color,
    pub text_color: Color,
    /// Where it sits in the user's order of their surfaces.
    pub order: u32,
    /// Whether a machine on the far end of a link may listen to this surface.
    ///
    /// **On the surface rather than on a port**, because that is what is
    /// shared: one heard on two ports is shared once, not twice.
    pub advertise: bool,
    /// Every port joined to it, either side. Which side each is on follows from
    /// its direction; see this module's own note.
    pub connections: Vec<Connection>,
}

impl Controller {
    /// Global, for the reason a mapping is: which hardware this desk answers to
    /// is a fact about the machine rather than about who is looking at it.
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// The key one controller is stored under: `controller[0x1f]`.
    pub fn key(id: ControllerId) -> ConfigKey {
        ConfigKey::field(ConfigField::Controller).with_id(id.into())
    }

    /// Which controller a key names, if it names one. The inverse of
    /// [`Controller::key`].
    pub fn id_of(key: &ConfigKey) -> Option<ControllerId> {
        match key.as_slice() {
            [
                crate::ConfigSegment::Field(ConfigField::Controller),
                crate::ConfigSegment::Id(id),
            ] => Some((*id).into()),
            _ => None,
        }
    }

    /// What this surface is joined to on one side of the desk.
    ///
    /// `Input` is what it hears — its controls; `Output` is what it is told on
    /// — its feedbacks. Answered against the ports the caller holds, because
    /// the side is the *port's* direction and nothing here stores a copy of it.
    pub fn side<'a>(
        &'a self,
        direction: crate::Direction,
        of: impl Fn(PortId) -> Option<crate::Direction> + 'a,
    ) -> impl Iterator<Item = Connection> + 'a {
        self.connections
            .iter()
            .copied()
            .filter(move |c| of(c.port) == Some(direction))
    }

    /// What this surface is drawn in, as the same [`Style`](crate::Style) a
    /// port carries.
    ///
    /// One type rather than a colour and a text colour handed around
    /// separately, so a controller and a port are drawn by the same code and
    /// cannot come to disagree about what an unchosen half means.
    pub fn style(&self) -> crate::Style {
        crate::Style::new(self.color, self.text_color)
    }

    /// What to call this surface: its own name, or its identifier where nobody
    /// has given it one.
    ///
    /// **One answer, on the type**, because both ends need it: the browser
    /// draws it and the server resolves it into the traffic window's rows, and
    /// two spellings of "what is this called" is how the same surface comes to
    /// read as two.
    pub fn label(&self, id: ControllerId) -> String {
        self.name.clone().unwrap_or_else(|| id.to_string())
    }

    /// How this surface is read where nothing names a port: what its
    /// connections agree on, and raw where it has none.
    ///
    /// **A surface fed over a link is the case with none.** It is joined to no
    /// port of this desk — what feeds it arrives from the machine sharing it —
    /// so there is nothing on it to read a protocol off, and what comes over
    /// the wire is taken as it arrives. Saying otherwise would take the far
    /// end's word for something the far end never said: the advertisement
    /// carries a name, whether it has feedback and who is driving it, and not
    /// how it is read.
    ///
    /// Where the connections disagree the first one wins, which is the only
    /// answer available and is why this is not asked wherever a port is in
    /// hand: [`Controller::protocol_of`] is exact and this is the fallback.
    pub fn protocol(&self) -> MidiProtocol {
        self.connections
            .first()
            .map(|connection| connection.protocol)
            .unwrap_or_default()
    }

    /// How this surface reads what crosses one port, if it is joined to it at
    /// all.
    ///
    /// **`None` is not a surface that reads it rawly**, and the difference
    /// matters: a port this controller has no connection to is one whose
    /// messages are none of its business, where a raw connection is one it
    /// reads and finds nothing in.
    pub fn protocol_of(&self, port: PortId) -> Option<MidiProtocol> {
        self.connections
            .iter()
            .find(|c| c.port == port)
            .map(|c| c.protocol)
    }

    /// Read one back, or `None` for a row this build cannot understand.
    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored<'_> = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        // **A connection this build cannot read is dropped, rather than taking
        // the surface with it.** A controller that lost one of three endpoints
        // is still that controller and is one press from whole; one that
        // vanished is a name, a colour and an arrangement nobody can get back.
        let connections = stored
            .connections
            .iter()
            .filter_map(|c| {
                Some(Connection {
                    port: c.port?.parse().ok()?,
                    protocol: c.protocol,
                })
            })
            .collect();

        Some(Self {
            name: stored.name.map(str::to_owned),
            color: stored.color,
            text_color: stored.text_color,
            order: stored.order,
            advertise: stored.advertise,
            connections,
        })
    }

    pub fn encode(&self) -> Option<Value> {
        let ports = self
            .connections
            .iter()
            .map(|c| c.port.to_string())
            .collect::<Vec<_>>();

        let connections = self
            .connections
            .iter()
            .zip(&ports)
            .map(|(c, port)| StoredConnection {
                port: Some(port.as_str()),
                protocol: c.protocol,
            })
            .collect();

        crate::value_of(&Stored {
            version: VERSION,
            name: self.name.as_deref(),
            color: self.color,
            text_color: self.text_color,
            order: self.order,
            advertise: self.advertise,
            connections,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::Direction;

    use super::*;

    fn controller() -> Controller {
        Controller {
            name: Some("Minilab".to_owned()),
            color: Color::new(0x20, 0x80, 0xc0, 0xff),
            text_color: Color::new(0xff, 0xff, 0xff, 0xff),
            order: 3,
            advertise: true,
            connections: vec![
                Connection {
                    port: PortId::new(0x1f),
                    protocol: MidiProtocol::Mcu,
                },
                Connection {
                    port: PortId::new(0x2c),
                    protocol: MidiProtocol::Raw,
                },
                Connection {
                    port: PortId::new(0x3d),
                    protocol: MidiProtocol::Mcu,
                },
            ],
        }
    }

    /// **A controller survives being written down and read back**, connections
    /// and all. The connections are the part that matters: they are what makes
    /// a run of ports one surface, and one that did not round-trip would be a
    /// desk that forgets which keyboard it is talking to.
    #[test]
    fn a_controller_round_trips_through_its_row() {
        let value = controller().encode().unwrap();
        assert_eq!(Controller::decode(&value), Some(controller()));
    }

    /// **A surface joined to nothing is still a surface.** One is made empty
    /// and given its ports afterwards, so the state between those two presses
    /// has to survive being written down — and a desk that dropped it would
    /// lose the name somebody had just typed.
    #[test]
    fn a_controller_joined_to_nothing_is_still_one() {
        let held = Controller {
            connections: Vec::new(),
            ..controller()
        };

        let value = held.encode().unwrap();
        assert_eq!(Controller::decode(&value), Some(held));
    }

    /// **Which side a connection is on is the port's direction and nothing
    /// else**, which is what keeps a surface from being joined to a port on the
    /// wrong side of itself: there is no second answer to disagree with the
    /// first.
    #[test]
    fn a_connections_side_is_its_ports_direction() {
        let held = controller();

        let of = |port: PortId| match port == PortId::new(0x3d) {
            true => Some(Direction::Output),
            false => Some(Direction::Input),
        };

        let controls = held.side(Direction::Input, of).collect::<Vec<_>>();
        let feedbacks = held.side(Direction::Output, of).collect::<Vec<_>>();

        assert_eq!(controls.len(), 2, "the two inputs are what it hears");
        assert_eq!(feedbacks.len(), 1, "the output is what it is told on");

        // And a port it is not joined to is on neither side, whatever its
        // direction: the sides are a reading of the connections rather than of
        // the desk.
        assert!(
            !controls.iter().chain(&feedbacks).any(|c| c.port == PortId::new(0x99)),
            "a port with no connection landed on a side"
        );
    }

    /// **A surface that does not read a port at all is not a surface that reads
    /// it rawly.** A raw connection is one it reads and finds nothing in; no
    /// connection is one whose messages are none of its business, and a caller
    /// that confused the two would decode every MIDI port on the machine.
    #[test]
    fn a_port_with_no_connection_has_no_protocol() {
        let held = controller();

        assert_eq!(
            held.protocol_of(PortId::new(0x1f)),
            Some(MidiProtocol::Mcu)
        );

        assert_eq!(
            held.protocol_of(PortId::new(0x2c)),
            Some(MidiProtocol::Raw)
        );

        assert_eq!(held.protocol_of(PortId::new(0x99)), None);
    }

    /// A row from a build this one does not understand reads as nothing, which
    /// is the reading every stored row here gets: a controller misread is a
    /// keyboard being read in a protocol nobody chose.
    #[test]
    fn a_row_from_another_build_is_not_half_read() {
        let value = crate::value_of(&Stored {
            version: VERSION + 1,
            name: Some("Minilab"),
            color: Color::EMPTY,
            text_color: Color::EMPTY,
            order: 0,
            advertise: false,
            connections: Vec::new(),
        })
        .unwrap();

        assert_eq!(Controller::decode(&value), None);
    }

    /// **A connection nobody gave a protocol is raw**, which is what every one
    /// is until somebody says otherwise — and what a row written before a third
    /// protocol existed has to go on meaning.
    #[test]
    fn a_connection_with_no_protocol_is_raw() {
        assert_eq!(MidiProtocol::default(), MidiProtocol::Raw);

        // Written as the text a `PortId` actually prints as, which is URL-safe
        // base64 rather than a decimal: a hand-written number does not parse,
        // and a connection whose port does not parse is dropped — so the row
        // would have arrived empty and this would have proven nothing.
        let port = PortId::new(0x1f).to_string();

        let value = crate::value_of(&Stored {
            version: VERSION,
            name: None,
            color: Color::EMPTY,
            text_color: Color::EMPTY,
            order: 0,
            advertise: false,
            connections: vec![StoredConnection {
                port: Some(port.as_str()),
                protocol: MidiProtocol::default(),
            }],
        })
        .unwrap();

        let held = Controller::decode(&value).unwrap();

        assert_eq!(
            held.connections.len(),
            1,
            "the connection was dropped, so what follows means nothing"
        );

        assert_eq!(held.connections[0].protocol, MidiProtocol::Raw);
    }
}
