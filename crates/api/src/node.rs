//! One device out in the graph, as this desk holds it.
//!
//! # What a node is, and what this is
//!
//! A node out in the graph is not livemix's. It was published by something else
//! — an interface, a bridge, another application — and it comes and goes as that
//! thing is plugged in, started and stopped. Nothing here changes any of that.
//!
//! What this holds is what *this desk* says about one: what to call it, and what
//! colour to draw it. Both are opinions about a thing somebody else owns, which
//! is why they are stored here rather than asked of the graph.
//!
//! # Keyed by an identifier, looked up by name
//!
//! The row is `node[<id>]`, as a controller's is, and the identifier is minted
//! once and never reused. The *name* the device publishes lives inside the row
//! and is what a newly discovered node is matched against.
//!
//! It is done that way round because the two questions have different answers. A
//! `node.name` is stable across a restart and is the only thing a device can be
//! recognised by, so it has to be what a lookup goes on; but it is also long,
//! arbitrary text, where a [`ConfigKey`] segment is a field, an index or an
//! identifier. Putting the name in the key would mean teaching a `Copy`,
//! fixed-size key type to carry unbounded text, for no gain over carrying it in
//! the row.
//!
//! # A colour before there is a row
//!
//! A device has its colour from the first moment it is drawn, and no row is
//! written to give it one: [`Node::seed`] hashes the published name and
//! [`Style::seeded`] turns that into the same band every other coloured thing on
//! the desk gets. So the row appears only when somebody says something, and what
//! it starts out holding is exactly what was already on screen.

use musli::{Decode, Encode};

use crate::{
    Color, ConfigField, ConfigKey, ConfigScope, NodeId, Style, Value, ValueExt, is_default,
};

/// What this build writes. A row of another version is dropped rather than
/// guessed at; see [`Node::decode`].
const VERSION: u32 = 1;

#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored<'de> {
    version: u32,
    /// The name the device publishes, which is what a discovered node is looked
    /// up by. Never absent: a row that has lost it names nothing and can never
    /// be matched to a device again.
    node: &'de str,
    #[musli(default, skip_encoding_if = is_default)]
    name: Option<&'de str>,
    #[musli(default, skip_encoding_if = is_default)]
    color: Color,
    #[musli(default, skip_encoding_if = is_default)]
    text_color: Color,
}

/// What this desk says about one device out in the graph.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Node {
    /// The `node.name` this row is about.
    pub node: String,
    /// What to call it instead of what it calls itself, where somebody has said.
    pub name: Option<String>,
    pub color: Color,
    pub text_color: Color,
}

impl Node {
    /// Global, for the reason a controller's row is: which machine is plugged
    /// into this one is a fact about the machine rather than about who is
    /// looking at it, and a colour that changed with the session would defeat
    /// the point of having one.
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// The key one device is stored under: `node[0x1f]`.
    pub fn key(id: NodeId) -> ConfigKey {
        ConfigKey::field(ConfigField::Node).with_id(id.into())
    }

    /// Which device a key names, if it names one. The inverse of [`Node::key`].
    pub fn id_of(key: &ConfigKey) -> Option<NodeId> {
        match key.as_slice() {
            [
                crate::ConfigSegment::Field(ConfigField::Node),
                crate::ConfigSegment::Id(id),
            ] => Some((*id).into()),
            _ => None,
        }
    }

    /// **The seed a device's colour comes off**, which is its published name and
    /// not its identifier.
    ///
    /// The identifier would be the obvious choice and is the wrong one: it is
    /// minted when somebody first says something about the device, so a colour
    /// seeded off it would be one colour before that moment and another after —
    /// the device would change colour the first time you opened its settings,
    /// which is the one moment you are looking straight at it.
    ///
    /// FNV-1a, for no reason beyond being a short hash with well-spread low
    /// bits; what spreads the *hues* is [`Style::seeded`].
    pub fn seed(node: &str) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;

        for byte in node.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x1000_0000_01b3);
        }

        hash
    }

    /// What a device with no row of its own is drawn in.
    pub fn seeded_style(node: &str) -> Style {
        Style::seeded(Node::seed(node))
    }

    /// What this device is drawn in, falling back to the seed for either half
    /// nobody has chosen — so a row that names only a colour still gets ink that
    /// reads on it.
    pub fn style(&self) -> Style {
        let seeded = Node::seeded_style(&self.node);

        Style::new(
            match self.color == Color::EMPTY {
                true => seeded.color,
                false => self.color,
            },
            match self.text_color == Color::EMPTY {
                true => seeded.text_color,
                false => self.text_color,
            },
        )
    }

    /// What to call this device: what somebody named it, or what it calls
    /// itself.
    pub fn label<'a>(&'a self, published: &'a str) -> &'a str {
        match self.name.as_deref() {
            Some(name) if !name.is_empty() => name,
            _ => published,
        }
    }

    /// Read one back, or `None` for a row this build cannot understand.
    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored<'_> = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        // A row naming no device is dropped: it can never be matched to one
        // again, so what it holds is a colour for nothing.
        if stored.node.is_empty() {
            return None;
        }

        Some(Self {
            node: stored.node.to_owned(),
            name: stored.name.map(str::to_owned),
            color: stored.color,
            text_color: stored.text_color,
        })
    }

    pub fn encode(&self) -> Option<Value> {
        crate::value_of(&Stored {
            version: VERSION,
            node: &self.node,
            name: self.name.as_deref(),
            color: self.color,
            text_color: self.text_color,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Node;
    use crate::{Color, ConfigKey, NodeId, Style};

    /// **A device's colour has to be the same before and after it has a row**,
    /// because the row is minted the moment somebody opens the device's
    /// settings — and a colour that moved then would move while being looked
    /// straight at.
    ///
    /// Which is the whole reason the seed is the published name and not the
    /// identifier: an identifier does not exist yet at the moment the colour is
    /// first needed.
    #[test]
    fn a_row_starts_out_holding_what_was_already_on_screen() {
        let published = "alsa_input.pci-0000_00_1f.3.analog-stereo";
        let seeded = Node::seeded_style(published);

        // The row as it is first written: the seed, made explicit.
        let held = Node {
            node: published.to_owned(),
            name: None,
            color: seeded.color,
            text_color: seeded.text_color,
        };

        assert_eq!(held.style(), seeded);

        // And a row that has lost a half falls back to the seed for that half
        // rather than to black, which is what `Color::EMPTY` would otherwise
        // draw as.
        let bare = Node {
            node: published.to_owned(),
            ..Node::default()
        };

        assert_eq!(bare.style(), seeded);
    }

    /// Two devices are two colours. A hash that fed [`Style::seeded`] its low
    /// bits badly would put a whole run of interfaces on one hue, which is the
    /// failure this is cheap insurance against.
    #[test]
    fn devices_are_told_apart_by_colour() {
        let names = [
            "alsa_input.pci-0000_00_1f.3.analog-stereo",
            "alsa_output.pci-0000_00_1f.3.analog-stereo",
            "Midi-Bridge",
            "Chromium",
        ];

        for (at, one) in names.iter().enumerate() {
            for other in &names[at + 1..] {
                assert_ne!(
                    Node::seeded_style(one).color,
                    Node::seeded_style(other).color,
                    "{one} and {other} are drawn the same",
                );
            }
        }

        // And the same name is the same colour every time, which is what makes
        // a device recognisable across a restart without anything being stored.
        assert_eq!(
            Node::seeded_style(names[0]),
            Node::seeded_style(names[0]),
            "a device's colour is not stable",
        );
    }

    /// A device answers to what somebody called it, and to what it calls itself
    /// where nobody has.
    #[test]
    fn a_name_given_here_wins_over_the_published_one() {
        let published = "alsa_input.pci-0000_00_1f.3.analog-stereo";

        let mut held = Node {
            node: published.to_owned(),
            ..Node::default()
        };

        assert_eq!(held.label(published), published);

        held.name = Some("Focusrite".to_owned());
        assert_eq!(held.label(published), "Focusrite");

        // Cleared back to nothing by emptying the field, which is what a text
        // input hands back — rather than leaving the device answering to the
        // empty string.
        held.name = Some(String::new());
        assert_eq!(held.label(published), published);
    }

    /// The key round-trips, or a row is written under a name nothing reads back.
    #[test]
    fn a_row_is_found_under_the_key_it_was_written_at() {
        let id = NodeId::new(0x1f);
        let key = Node::key(id);

        assert_eq!(Node::id_of(&key), Some(id));
        assert_eq!(key.to_string(), "node[0x1f]");

        // And a key of another shape names no device, so a stray row cannot be
        // read as one.
        assert_eq!(
            Node::id_of(&ConfigKey::field(crate::ConfigField::Name)),
            None
        );
    }

    /// A row that names no device is dropped: it can never be matched to one
    /// again, so what it holds is a colour for nothing.
    #[test]
    fn a_row_naming_no_device_is_dropped() {
        let empty = Node {
            node: String::new(),
            name: Some("Focusrite".to_owned()),
            color: Color::new(1, 2, 3, 0xff),
            text_color: Style::INK,
        };

        let value = empty.encode().expect("it encodes");
        assert_eq!(Node::decode(&value), None);
    }
}
