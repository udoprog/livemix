//! One controller, as the desk holds it.
//!
//! # Three links, and this is the third
//!
//! An external MIDI port is found by a [`Rule`](crate::Rule); a rule is written
//! on an ordinary MIDI port of the desk; and that port is **connected** to a
//! controller, which is the controller itself. The first two links existed before
//! this did, and between them they could say what a port listens to and nothing
//! about what the thing on the other end *is*.
//!
//! # A port is a control port because a connection says so
//!
//! There is no flag on a port. A port named by no connection is an ordinary
//! MIDI channel, and one named by a connection is a controller's — which is one
//! fact in one place rather than a switch and an association that can disagree.
//!
//! # A controller is not its ports
//!
//! Everything a person says about a controller is said about the whole: what it is
//! called, what colour it is, whether it is shared, where it sits in their own
//! order. Said per port instead, each is repeated as many times as the controller
//! has endpoints and is free to disagree with itself.
//!
//! # The protocol is on the connection, not on the controller
//!
//! Deliberately, and it was chosen knowing what it allows: one controller may
//! hear one port as raw MIDI and another as MCU. So the protocol lives on
//! [`Connection`], and a controller carries none.
//!
//! # Which side a connection is on is not stored
//!
//! It follows from the port's direction — an input is one of the controller's
//! **controls**, an output one of its **feedbacks** — and a port's direction is
//! fixed when it is made. Storing the side as well would be a second answer to
//! a settled question, and the only thing a second answer can do is disagree.

use musli::{Decode, Encode};

use crate::{
    Color, ConfigField, ConfigKey, ConfigScope, ControllerId, PortId, Value, ValueExt, is_default,
};

/// Bumped only if the shape changes incompatibly. An unrecognized version reads
/// as nothing rather than as a half-understood controller, which is the reading
/// every stored row here gets: a controller livemix has misread is one reading
/// a keyboard in a protocol nobody chose.
/// **Two, because a controller owns its ports now rather than naming them.** A row
/// written before this holds a list of connections to ports somebody made by
/// hand, and there is nothing to turn one into: the ports it names are ports of
/// the desk that this controller does not own and must not adopt. The rows read as
/// nothing and the controllers are made again, which is the reading an
/// unrecognized row already gets everywhere else here.
const VERSION: u32 = 2;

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
    /// stream — a controller in this mode expects to be told things.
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
    protocol: MidiProtocol,
    #[musli(default, skip_encoding_if = is_default)]
    feedback: bool,
    /// The ports the server drew for it, as the text a [`PortId`] prints as —
    /// for the reason [`crate::MidiMapping`] stores its address as text: this
    /// column is JSON, and what survives that leg is what `crate::stored`
    /// measures.
    #[musli(default, skip_encoding_if = is_default)]
    control: Option<&'de str>,
    #[musli(default, skip_encoding_if = is_default)]
    mouth: Option<&'de str>,
}

/// One controller: what it is called, what it looks like, and the ports it
/// owns.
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
    /// Where it sits in the user's order of their controllers.
    pub order: u32,
    /// Whether a machine on the far end of a link may listen to this controller.
    ///
    /// **On the controller rather than on a port**, because that is what is
    /// shared: a controller is shared, not an ear.
    pub advertise: bool,
    /// How what arrives is read, and how what goes out is written.
    ///
    /// **One per controller**, because a controller speaks one language: it was on the
    /// connection while a port could be joined to several controllers that each
    /// read it their own way, and a controller that owns its ports is the only
    /// thing reading them.
    pub protocol: MidiProtocol,
    /// Whether it is to be *told* as well as heard, which is what makes it an
    /// output port as well as an input one.
    ///
    /// A switch rather than a port somebody makes: a controller with motors is a
    /// fact about the hardware, and what follows from it — the port, the place
    /// on the Outputs page, the claim another machine can take — is the desk's
    /// to arrange.
    pub feedback: bool,
    /// The port it hears on, and the port it is told on.
    ///
    /// **Drawn by the server and written back here, not chosen.** A port's
    /// identifier is the server's to hand out, so a browser cannot make one and
    /// name it in the same breath; the reconcile pass makes what a controller is
    /// missing and unmakes what it no longer asks for. `None` is a controller whose
    /// ports have not been made yet, which is every controller for as long as it
    /// takes one pass to notice.
    pub control: Option<PortId>,
    pub mouth: Option<PortId>,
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

    /// The port on one side of this controller.
    ///
    /// `Input` is what it hears on — its control port; `Output` is what it is
    /// told on — its feedback port, which it has only where it asked for one.
    ///
    /// **No longer answered against the ports the caller holds.** It used to be,
    /// because a controller *named* ports somebody else made and the side was the
    /// port's own direction. A controller owns its ports now, so which is which is
    /// a fact about the controller and there is nothing to look up.
    pub fn side(&self, direction: crate::Direction) -> Option<PortId> {
        match direction {
            crate::Direction::Input => self.control,
            crate::Direction::Output => self.mouth,
        }
    }

    /// Every port this controller owns, in no particular order.
    ///
    /// What goes when it goes, and what the desk has to have made for it; see
    /// the reconcile pass, which is the only thing that makes or unmakes one.
    pub fn ports(&self) -> impl Iterator<Item = PortId> + '_ {
        self.control.into_iter().chain(self.mouth)
    }

    /// What this controller is drawn in, as the same [`Style`](crate::Style) a
    /// port carries.
    ///
    /// One type rather than a colour and a text colour handed around
    /// separately, so a controller and a port are drawn by the same code and
    /// cannot come to disagree about what an unchosen half means.
    pub fn style(&self) -> crate::Style {
        crate::Style::new(self.color, self.text_color)
    }

    /// What to call this controller: its own name, or its identifier where nobody
    /// has given it one.
    ///
    /// **One answer, on the type**, because both ends need it: the browser
    /// draws it and the server resolves it into the traffic window's rows, and
    /// two spellings of "what is this called" is how the same controller comes to
    /// read as two.
    pub fn label(&self, id: ControllerId) -> String {
        self.name.clone().unwrap_or_else(|| id.to_string())
    }

    /// How this controller reads one of its ports, or `None` for a port that is
    /// not one of them.
    ///
    /// **`None` is not a controller that reads it rawly**, and the difference
    /// matters: a port this controller does not own is one whose messages are none
    /// of its business, where a raw one is a port it reads and finds nothing in.
    pub fn protocol_of(&self, port: PortId) -> Option<MidiProtocol> {
        self.ports().any(|held| held == port).then_some(self.protocol)
    }

    /// Read one back, or `None` for a row this build cannot understand.
    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored<'_> = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        // **A port this build cannot read is dropped, rather than taking the
        // controller with it.** A controller that lost the identifier of a port is
        // still that controller -- the reconcile pass makes it another and it is
        // whole again -- where one that vanished is a name, a colour and an
        // arrangement nobody can get back.
        Some(Self {
            name: stored.name.map(str::to_owned),
            color: stored.color,
            text_color: stored.text_color,
            order: stored.order,
            advertise: stored.advertise,
            protocol: stored.protocol,
            feedback: stored.feedback,
            control: stored.control.and_then(|port| port.parse().ok()),
            mouth: stored.mouth.and_then(|port| port.parse().ok()),
        })
    }

    pub fn encode(&self) -> Option<Value> {
        let control = self.control.map(|port| port.to_string());
        let mouth = self.mouth.map(|port| port.to_string());

        crate::value_of(&Stored {
            version: VERSION,
            name: self.name.as_deref(),
            color: self.color,
            text_color: self.text_color,
            order: self.order,
            advertise: self.advertise,
            protocol: self.protocol,
            feedback: self.feedback,
            control: control.as_deref(),
            mouth: mouth.as_deref(),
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
            protocol: MidiProtocol::Mcu,
            feedback: true,
            control: Some(PortId::new(0x1f)),
            mouth: Some(PortId::new(0x2c)),
        }
    }

    /// **A controller survives being written down and read back**, its ports and
    /// all. The ports are the part that matters: they are what the desk made
    /// for it, and one that did not round-trip would be a desk that makes a
    /// second pair on every restart and leaves the first standing.
    #[test]
    fn a_controller_round_trips_through_its_row() {
        let value = controller().encode().unwrap();
        assert_eq!(Controller::decode(&value), Some(controller()));
    }

    /// **A controller whose ports have not been made yet is still a controller.** One
    /// is made on its own page and the desk draws its ports on the next pass,
    /// so the state between those two moments has to survive being written down
    /// — and a desk that dropped it would lose the name somebody had just
    /// typed.
    #[test]
    fn a_controller_with_no_ports_yet_is_still_one() {
        let held = Controller {
            control: None,
            mouth: None,
            ..controller()
        };

        let value = held.encode().unwrap();
        assert_eq!(Controller::decode(&value), Some(held));
    }

    /// **Which side a port is on is a fact about the controller**, now that the
    /// controller owns it. It used to be the port's own direction, looked up
    /// against the desk, because a controller named ports somebody else had made.
    #[test]
    fn a_controllers_sides_are_its_own_two_ports() {
        let held = controller();

        assert_eq!(held.side(Direction::Input), Some(PortId::new(0x1f)));
        assert_eq!(held.side(Direction::Output), Some(PortId::new(0x2c)));

        // A controller with no feedback has nothing on that side, which is what
        // makes it an input port and not also an output one.
        let deaf = Controller {
            feedback: false,
            mouth: None,
            ..controller()
        };

        assert_eq!(deaf.side(Direction::Output), None);
        assert_eq!(deaf.ports().count(), 1);
    }

    /// **A controller that does not own a port at all is not a controller that reads
    /// it rawly.** A raw port is one it reads and finds nothing in; a port it
    /// does not own is one whose messages are none of its business, and a
    /// caller that confused the two would decode every MIDI port on the
    /// machine.
    #[test]
    fn a_port_it_does_not_own_has_no_protocol() {
        let held = controller();

        assert_eq!(
            held.protocol_of(PortId::new(0x1f)),
            Some(MidiProtocol::Mcu),
            "its own control port is read in its own protocol"
        );

        assert_eq!(held.protocol_of(PortId::new(0x2c)), Some(MidiProtocol::Mcu));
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
            protocol: MidiProtocol::Raw,
            feedback: false,
            control: None,
            mouth: None,
        })
        .unwrap();

        assert_eq!(Controller::decode(&value), None);
    }

    /// **A controller nobody gave a protocol is raw**, which is what every one is
    /// until somebody says otherwise — and what a row written before a third
    /// protocol existed has to go on meaning.
    #[test]
    fn a_controller_with_no_protocol_is_raw() {
        assert_eq!(MidiProtocol::default(), MidiProtocol::Raw);

        // Written as the text a `PortId` actually prints as, which is URL-safe
        // base64 rather than a decimal: a hand-written number does not parse,
        // and a port that does not parse is dropped — so the row would have
        // arrived without one and this would have proven nothing.
        let port = PortId::new(0x1f).to_string();

        let value = crate::value_of(&Stored {
            version: VERSION,
            name: None,
            color: Color::EMPTY,
            text_color: Color::EMPTY,
            order: 0,
            advertise: false,
            protocol: MidiProtocol::default(),
            feedback: false,
            control: Some(port.as_str()),
            mouth: None,
        })
        .unwrap();

        let held = Controller::decode(&value).unwrap();

        assert_eq!(
            held.control,
            Some(PortId::new(0x1f)),
            "the port was dropped, so what follows means nothing"
        );

        assert_eq!(held.protocol, MidiProtocol::Raw);
    }
}
