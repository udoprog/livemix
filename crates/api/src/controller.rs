//! One controller, as the desk holds it.

use musli::{Decode, Encode};

use crate::{
    Color, ConfigField, ConfigKey, ConfigScope, ControllerId, Value, ValueExt, is_default,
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
const VERSION: u32 = 3;

/// What a connection speaks.
#[derive(Debug, Default, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, name_all = "kebab-case")]
pub enum MidiProtocol {
    #[default]
    Raw,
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
    #[musli(default, skip_encoding_if = is_default)]
    order: u32,
    #[musli(default, skip_encoding_if = is_default)]
    advertise: bool,
    #[musli(default, skip_encoding_if = is_default)]
    protocol: MidiProtocol,
    #[musli(default, skip_encoding_if = is_default)]
    feedback: bool,
}

/// One controller: what it is called, what it looks like, and how it is read.
/// **It does not name its ports**; a port names the controllers that read it,
/// so there is one place the join is written and nothing to keep in step.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Controller {
    pub name: Option<String>,
    pub color: Color,
    pub text_color: Color,
    pub order: u32,
    pub advertise: bool,
    pub protocol: MidiProtocol,
    pub feedback: bool,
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

    /// What this controller is drawn in, as the same [`Style`](crate::Style) a
    /// port carries.
    pub fn style(&self) -> crate::Style {
        crate::Style::new(self.color, self.text_color)
    }

    /// What to call this controller: its own name, or its identifier where nobody
    /// has given it one.
    pub fn label(&self, id: ControllerId) -> String {
        self.name.clone().unwrap_or_else(|| id.to_string())
    }

    /// The name a new controller takes: `Controller N`, for the lowest `N` no
    /// name in `taken` already has.
    pub fn next_name<'a>(taken: impl IntoIterator<Item = &'a str>) -> String {
        let taken = taken.into_iter().collect::<std::collections::HashSet<_>>();

        let mut n = 1u32;

        loop {
            let name = format!("Controller {n}");

            if !taken.contains(name.as_str()) {
                return name;
            }

            n = n.saturating_add(1);
        }
    }

    /// Read one back, or `None` for a row this build cannot understand.
    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored<'_> = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        Some(Self {
            name: stored.name.map(str::to_owned),
            color: stored.color,
            text_color: stored.text_color,
            order: stored.order,
            advertise: stored.advertise,
            protocol: stored.protocol,
            feedback: stored.feedback,
        })
    }

    pub fn encode(&self) -> Option<Value> {
        crate::value_of(&Stored {
            version: VERSION,
            name: self.name.as_deref(),
            color: self.color,
            text_color: self.text_color,
            order: self.order,
            advertise: self.advertise,
            protocol: self.protocol,
            feedback: self.feedback,
        })
    }
}

#[cfg(test)]
mod tests {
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
        }
    }

    /// **A controller survives being written down and read back.** What it is -
    /// its name, its colours, the protocol it is read in - is all its row holds
    /// now; the ports it is reached through are named by the ports themselves.
    #[test]
    fn a_controller_round_trips_through_its_row() {
        let value = controller().encode().unwrap();
        assert_eq!(Controller::decode(&value), Some(controller()));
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

        let value = crate::value_of(&Stored {
            version: VERSION,
            name: Some("Minilab"),
            color: Color::EMPTY,
            text_color: Color::EMPTY,
            order: 0,
            advertise: false,
            protocol: MidiProtocol::default(),
            feedback: false,
        })
        .unwrap();

        let held = Controller::decode(&value).unwrap();

        assert_eq!(
            held.name.as_deref(),
            Some("Minilab"),
            "the row was not read at all, so what follows means nothing"
        );

        assert_eq!(held.protocol, MidiProtocol::Raw);
    }

    /// **A new controller takes the lowest free number**, filling a gap left by
    /// one removed or renamed before counting past the end.
    #[test]
    fn a_new_controller_is_named_by_the_lowest_free_number() {
        assert_eq!(Controller::next_name([]), "Controller 1");
        assert_eq!(
            Controller::next_name(["Controller 1", "Controller 2"]),
            "Controller 3"
        );
        assert_eq!(
            Controller::next_name(["Controller 1", "Controller 3", "Minilab"]),
            "Controller 2"
        );
        assert_eq!(
            Controller::next_name(["Controller 2", "controller 1"]),
            "Controller 1"
        );
    }
}
