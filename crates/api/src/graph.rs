//! What livemix sees of the PipeWire graph around it.
//!
//! These are observations, not configuration: nothing here is persisted, and
//! every one of them disappears when the object it describes leaves the graph.
//! That is why one definition serves all three layers: the server holds these
//! in shared state, sends these on the wire, and the browser keeps these in its
//! model. There is no load-time form to convert from and no column to widen, so
//! restating the same four fields three times would buy nothing but three
//! places to forget a key.
//!
//! **Properties are carried whole.** A node or a port is matched by what it says
//! about itself (see [`crate::Rule`]), and which keys that will be is the
//! user's business rather than ours, so the model that reaches the browser is
//! the one the registry announced, not the handful of keys some earlier version
//! of this file thought worth keeping.

use core::fmt;
use core::str::FromStr;
use std::collections::BTreeMap;
use std::collections::btree_map;

use musli::{Decode, Encode};
#[cfg(feature = "yew")]
use yew::html::IntoPropValue;
#[cfg(feature = "yew")]
use yew::virtual_dom::{Key, VNode};

use crate::{AudioBackendKind, Direction, Properties, Union};

/// The `node.name` property: what a link names a node by.
const NODE_NAME: &str = "node.name";
/// The `node.description` property: what a node is called, as opposed to what
/// it is named.
const NODE_DESCRIPTION: &str = "node.description";
/// The `port.name` property: what a link names a port by.
const PORT_NAME: &str = "port.name";
/// The `object.path` property, which both nodes and ports may carry.
const OBJECT_PATH: &str = "object.path";
/// The `audio.channel` property, which only audio ports carry.
const AUDIO_CHANNEL: &str = "audio.channel";

/// The `livemix.backend` property: which audio backend a node came out of.
///
/// **The one key here that no audio server sets.** Everything else in this file
/// is a property some graph announced about itself; this one is livemix's own,
/// stamped on every node it publishes, and it exists because the graph a rule is
/// written against is no longer necessarily *the* graph. `pipewire` and `wasapi`
/// are the two so far.
///
/// The value is always an [`AudioBackendKind::name`] rather than a spelling of
/// its own, so the key a rule matches on and the backend a person picks in the
/// settings page can never drift apart.
///
/// Namespaced under `livemix.` so it can never collide with a real key, and
/// stamped on **both** backends rather than left absent on one: a rule that has
/// to be written as "the backend is wasapi, or there is no backend at all"
/// is a rule that silently widens the day a third backend arrives.
pub const BACKEND: &str = "livemix.backend";

/// The id PipeWire gave an object in its graph.
///
/// Scoped to one run of the daemon and never stored: an interface that is
/// unplugged and plugged back in comes back under a new one, which is the whole
/// reason a link is written as a rule over properties rather than as an id.
///
/// Displayed as the decimal number `pw-dump` and `pw-cli` print, so what is on
/// screen can be looked up with the tools everything else in the graph is
/// looked at through.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[repr(transparent)]
#[musli(transparent)]
pub struct GlobalId(u32);

impl GlobalId {
    /// Construct an id from the raw number PipeWire assigned.
    #[inline]
    pub const fn new(id: u32) -> Self {
        Self(id)
    }

    /// The raw number PipeWire assigned.
    #[inline]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl fmt::Display for GlobalId {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Debug for GlobalId {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for GlobalId {
    type Err = core::num::ParseIntError;

    #[inline]
    fn from_str(string: &str) -> Result<Self, Self::Err> {
        Ok(Self(string.parse()?))
    }
}

#[cfg(feature = "yew")]
impl IntoPropValue<VNode> for GlobalId {
    #[inline]
    fn into_prop_value(self) -> VNode {
        self.to_string().into()
    }
}

#[cfg(feature = "yew")]
impl From<GlobalId> for Key {
    #[inline]
    fn from(id: GlobalId) -> Self {
        Key::from(u128::from(id.0))
    }
}

/// The properties one object in the graph announced itself with.
///
/// Ordered, so that a browser listing them shows the same order every time and
/// two objects can be compared line by line. Nothing here interprets a value:
/// PipeWire property values are strings, and what a particular key means is
/// between the object that published it and the rule that names it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Encode, Decode)]
#[musli(transparent)]
pub struct Props(BTreeMap<String, String>);

impl Props {
    /// An empty set of properties.
    #[inline]
    pub fn new() -> Self {
        Self(BTreeMap::new())
    }

    /// The value of one property.
    #[inline]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    /// Whether the object carries this property at all.
    #[inline]
    pub fn contains(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    /// Every property, in key order.
    #[inline]
    pub fn iter(&self) -> btree_map::Iter<'_, String, String> {
        self.0.iter()
    }

    /// How many properties there are.
    #[inline]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there are no properties at all.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Add a property.
    #[inline]
    pub fn insert(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.0.insert(key.into(), value.into());
    }
}

impl Properties for Props {
    #[inline]
    fn get(&self, key: &str) -> Option<&str> {
        Props::get(self, key)
    }
}

impl<K, V> FromIterator<(K, V)> for Props
where
    K: Into<String>,
    V: Into<String>,
{
    #[inline]
    fn from_iter<I>(iter: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
    {
        Self(
            iter.into_iter()
                .map(|(key, value)| (key.into(), value.into()))
                .collect(),
        )
    }
}

impl<'a> IntoIterator for &'a Props {
    type Item = (&'a String, &'a String);
    type IntoIter = btree_map::Iter<'a, String, String>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// A node in the PipeWire graph.
///
/// Only nodes with at least one port livemix could link to are reported: a node
/// with nothing to patch is a row in a patchbay that does nothing, and no rule
/// can name a port that is not there.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct GraphNode {
    /// The id PipeWire gave this node.
    pub id: GlobalId,
    /// Everything the node says about itself.
    pub props: Props,
}

impl GraphNode {
    /// The `node.name`, which is what a link names a node by.
    #[inline]
    pub fn name(&self) -> Option<&str> {
        self.props.get(NODE_NAME)
    }

    /// The `node.description`: what the node is called, as opposed to what it is
    /// named.
    #[inline]
    pub fn description(&self) -> Option<&str> {
        self.props.get(NODE_DESCRIPTION)
    }

    /// The `object.path`, if the node carries one.
    #[inline]
    pub fn object_path(&self) -> Option<&str> {
        self.props.get(OBJECT_PATH)
    }

    /// Which audio backend this node came out of, as it was stamped. See
    /// [`BACKEND`].
    ///
    /// `None` only for a node published by a livemix old enough to predate the
    /// key, which is worth tolerating rather than asserting against: an
    /// observation that arrives without it is still a node that can be patched.
    #[inline]
    pub fn backend(&self) -> Option<&str> {
        self.props.get(BACKEND)
    }

    /// The same, resolved to the backend it names.
    ///
    /// `None` where the node predates the key *or* names a backend this build
    /// has never heard of - a newer livemix wrote it, and the honest answer is
    /// that this one cannot say which group the node belongs in.
    #[inline]
    pub fn backend_kind(&self) -> Option<AudioBackendKind> {
        self.backend()?.parse().ok()
    }

    /// What to put on screen for this node: its description where it has one,
    /// its name otherwise, and its id if it has neither: an unnamed row is
    /// still a row somebody has to be able to point at.
    #[inline]
    pub fn label(&self) -> String {
        match self.description().or_else(|| self.name()) {
            Some(label) => label.to_owned(),
            None => self.id.to_string(),
        }
    }
}

/// A port in the PipeWire graph, belonging to a [`GraphNode`].
///
/// Only audio ports are reported. livemix mixes audio and nothing else, so a
/// MIDI or video port is one that could be shown, named in a rule, and then not
/// linked, which is worse than not offering it.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct GraphPort {
    /// The id PipeWire gave this port.
    pub id: GlobalId,
    /// The node that owns it, which is always one this client has also been
    /// told about: a port arrives after its node and leaves before it.
    pub node: GlobalId,
    /// Which way the port faces. Also in `props` as `port.direction`, and kept
    /// here because everything that draws or links a port filters on it.
    pub direction: Direction,
    /// Everything the port says about itself.
    pub props: Props,
}

impl GraphPort {
    /// The `port.name`, which is what a link names a port by.
    #[inline]
    pub fn name(&self) -> Option<&str> {
        self.props.get(PORT_NAME)
    }

    /// The `audio.channel` (`FL`, `FR`, `MONO`, …), if the port carries one.
    #[inline]
    pub fn audio_channel(&self) -> Option<&str> {
        self.props.get(AUDIO_CHANNEL)
    }

    /// The `object.path`, if the port carries one of its own. A port often does
    /// not, and its node's is the next best thing; see [`GraphPort::matched`],
    /// which is that rule stated once for every key rather than for this one.
    #[inline]
    pub fn object_path(&self) -> Option<&str> {
        self.props.get(OBJECT_PATH)
    }

    /// What to put on screen for this port: its name, or its id if it has none.
    #[inline]
    pub fn label(&self) -> String {
        match self.name() {
            Some(label) => label.to_owned(),
            None => self.id.to_string(),
        }
    }

    /// This port's properties over its node's, which is what a rule is matched
    /// against.
    ///
    /// A rule names `node.name` and `port.name` in one breath because that is
    /// how a person thinks of a port (as this channel of that device), so the
    /// two property sets are read as one. The port's own win, which matters for
    /// the few keys both carry (`object.path`, `media.class`): the more
    /// specific object is the one being asked about.
    #[inline]
    pub fn matched<'a>(&'a self, node: &'a GraphNode) -> Union<&'a Props, &'a Props> {
        Union(&self.props, &node.props)
    }
}

#[cfg(test)]
mod tests {
    use super::BACKEND;
    use crate::{AudioBackendKind, Direction, GlobalId, GraphNode, GraphPort, Props, Rule};

    fn node() -> GraphNode {
        GraphNode {
            id: GlobalId::new(41),
            props: [
                ("node.name", "alsa_input.usb-Focusrite"),
                ("node.description", "Scarlett 2i2"),
                ("object.path", "alsa:pcm:0"),
            ]
            .into_iter()
            .collect(),
        }
    }

    fn port() -> GraphPort {
        GraphPort {
            id: GlobalId::new(42),
            node: GlobalId::new(41),
            direction: Direction::Output,
            props: [
                ("port.name", "capture_FL"),
                ("audio.channel", "FL"),
                ("object.path", "alsa:pcm:0:capture_0"),
            ]
            .into_iter()
            .collect(),
        }
    }

    #[test]
    fn a_port_is_matched_together_with_its_node() {
        let node = node();
        let port = port();
        let props = port.matched(&node);

        // Which is what lets one rule name the device and the channel, the way
        // a person names them.
        let rule = Rule::parse(r#"node.name ~ "^alsa_" and port.name = "capture_FL""#).unwrap();
        assert!(rule.is_match(&props));

        // Where both carry a key, the port's own answer is the one given.
        let rule = Rule::parse(r#"object.path = "alsa:pcm:0:capture_0""#).unwrap();
        assert!(rule.is_match(&props));

        // A key neither of them carries is absent, not empty.
        let rule = Rule::parse("media.class is unset").unwrap();
        assert!(rule.is_match(&props));
    }

    #[test]
    fn a_label_is_always_something_that_can_be_pointed_at() {
        assert_eq!(node().label(), "Scarlett 2i2");
        assert_eq!(port().label(), "capture_FL");

        // A node with nothing to call it is still a row somebody has to be able
        // to name, so it falls back to the number `pw-dump` shows.
        let anonymous = GraphNode {
            id: GlobalId::new(41),
            props: Props::new(),
        };

        assert_eq!(anonymous.label(), "41");
    }
    /// **The key and its values are a compatibility surface.** Every stored link
    /// that names a backend names it by this spelling, so a rename here quietly
    /// retires whatever anybody had patched.
    #[test]
    fn the_stamped_backend_is_spelled_the_way_it_is_configured() {
        assert_eq!(BACKEND, "livemix.backend");

        for &kind in AudioBackendKind::ALL {
            let node = GraphNode {
                id: GlobalId::new(1),
                props: [(BACKEND, kind.name())].into_iter().collect(),
            };

            // What is stamped is what a rule matches on, and what it resolves
            // back to is the same backend the settings page names.
            assert_eq!(node.backend(), Some(kind.name()));
            assert_eq!(node.backend_kind(), Some(kind));
        }
    }

    /// A node from a livemix that predates the key, or from one newer than this
    /// build, is still a node that can be patched.
    #[test]
    fn an_unstamped_or_unknown_backend_is_not_a_failure() {
        let anonymous = GraphNode {
            id: GlobalId::new(1),
            props: Props::new(),
        };

        assert_eq!(anonymous.backend(), None);
        assert_eq!(anonymous.backend_kind(), None);

        let future = GraphNode {
            id: GlobalId::new(2),
            props: [(BACKEND, "coreaudio")].into_iter().collect(),
        };

        assert_eq!(future.backend(), Some("coreaudio"));
        assert_eq!(future.backend_kind(), None);
    }
}
