//! Model of the live PipeWire graph as observed through the registry, plus the
//! identifier for link objects created by this client.

use protocol::{Properties, prop};

use crate::{Direction, GlobalId, PortId};

/// Identifier for a PipeWire link object created by this client.
///
/// This is a purely local handle allocated when [`Stream::create_graph_link`]
/// is called. It is stable for the lifetime of the created link and is used to
/// correlate the subsequent bind/removal events.
///
/// [`Stream::create_graph_link`]: crate::Stream::create_graph_link
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct GraphLinkObjectId(u32);

impl GraphLinkObjectId {
    /// Construct a new identifier from a raw `u32`.
    ///
    /// Only [`Stream::create_graph_link`] hands one out in earnest; it is public
    /// for the same reason every other identifier here is, so an owner of one
    /// can name it — a test standing a link up without a graph behind it, above
    /// all.
    ///
    /// [`Stream::create_graph_link`]: crate::Stream::create_graph_link
    #[inline]
    pub fn new(id: u32) -> Self {
        Self(id)
    }

    /// Get the raw `u32` representation.
    #[inline]
    pub fn get(self) -> u32 {
        self.0
    }
}

impl core::fmt::Debug for GraphLinkObjectId {
    #[inline]
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.0.fmt(f)
    }
}

/// An external node observed in the PipeWire graph.
///
/// The properties are kept whole rather than being read into the handful of
/// keys this crate happens to name: what a caller wants to match a node on is
/// the caller's business, and a model that keeps only what it understood is one
/// that has to be extended every time somebody asks a new question of it. The
/// accessors below are the keys *this* crate acts on.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct GraphNode {
    /// The global id of the node.
    pub id: GlobalId,
    /// Every property the registry announced this node with.
    pub props: Properties,
}

impl GraphNode {
    /// The `node.name` property, which is what a link names a node by.
    #[inline]
    pub fn name(&self) -> Option<&str> {
        self.props.get(prop::NODE_NAME)
    }

    /// The `node.description` property, which is what a node is *called* as
    /// opposed to what it is named.
    #[inline]
    pub fn description(&self) -> Option<&str> {
        self.props.get(prop::NODE_DESCRIPTION)
    }

    /// The `object.path` property, if present.
    #[inline]
    pub fn object_path(&self) -> Option<&str> {
        self.props.get(prop::OBJECT_PATH)
    }
}

/// A port observed in the PipeWire graph.
///
/// This covers both external ports and the ports belonging to our own
/// client-nodes (once the server has echoed them back through the registry).
///
/// Its properties are kept whole for the reason [`GraphNode`]'s are. What is
/// held beside them is what the port is *placed* by (which node owns it, which
/// way it faces), since those are read back out of the graph rather than asked
/// about a port in isolation.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct GraphPort {
    /// The global id of the port itself.
    pub id: GlobalId,
    /// The global id of the node that owns the port.
    pub node: GlobalId,
    /// The `port.id` index within the owning node.
    pub port_index: PortId,
    /// The direction of the port.
    pub direction: Direction,
    /// Every property the registry announced this port with.
    pub props: Properties,
}

impl GraphPort {
    /// The `port.name` property, which is what a link names a port by.
    #[inline]
    pub fn name(&self) -> Option<&str> {
        self.props.get(prop::PORT_NAME)
    }

    /// The `port.alias` property, if present.
    #[inline]
    pub fn alias(&self) -> Option<&str> {
        self.props.get(prop::PORT_ALIAS)
    }

    /// The `audio.channel` property (e.g. `"FL"`), which only audio ports carry.
    #[inline]
    pub fn audio_channel(&self) -> Option<&str> {
        self.props.get(prop::AUDIO_CHANNEL)
    }

    /// Whether this is an audio port, as opposed to MIDI/video/control.
    #[inline]
    pub fn is_audio(&self) -> bool {
        self.props
            .get(prop::FORMAT_DSP)
            .is_some_and(|f| f.contains("audio"))
            || self.audio_channel().is_some()
    }

    /// Whether this carries a sequence of MIDI events.
    ///
    /// Both spellings, because both are in the wild: `8 bit raw midi` is what a
    /// device has always published, and UMP is what a MIDI 2.0 one does. livemix
    /// reads only the first (see `mixer::notes`), but what a *port* carries is a
    /// different question from what this build can interpret — and a keyboard
    /// left out of the patchbay because of the second is a keyboard nobody can
    /// wire.
    #[inline]
    pub fn is_midi(&self) -> bool {
        self.props
            .get(prop::FORMAT_DSP)
            .is_some_and(|f| f.contains("midi") || f.contains("UMP"))
    }

    /// Whether livemix carries what this port carries at all.
    ///
    /// The question the patchbay asks, and it is *not* "is it audio". A graph
    /// holds video ports and control ports too, and neither is something a desk
    /// can be wired to — but MIDI is, and a filter written as "audio" left every
    /// keyboard and every control surface out of the one window that exists to
    /// find them in.
    #[inline]
    pub fn is_signal(&self) -> bool {
        self.is_audio() || self.is_midi()
    }
}

/// A link observed in the PipeWire graph: two ports somebody joined, whoever
/// that was.
///
/// **Not a [`GraphLinkObjectId`], and deliberately a different word.** That
/// names a link *this client asked for*, by a handle allocated before the
/// daemon had answered with anything; this is a global the registry announced,
/// and most of them were made by somebody else — a patchbay, `pw-link`, a
/// session manager putting a device back where it was. A caller that wants to
/// know what the graph is actually wired like has to read these, since a link
/// it created itself is the one case it already knew about.
///
/// The four endpoint ids are read out of the properties at announce time rather
/// than kept whole, because unlike a node or a port a link *is* its endpoints:
/// there is no question to ask of one that is not answered by the pair, and a
/// link whose properties cannot be parsed into a pair is one nothing could act
/// on.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct GraphConnection {
    /// The global id of the link itself, which is what destroying it names.
    pub id: GlobalId,
    /// The node and port the link takes its signal from.
    pub output_node: GlobalId,
    pub output_port: GlobalId,
    /// The node and port the link delivers it to.
    pub input_node: GlobalId,
    pub input_port: GlobalId,
}

impl GraphConnection {
    /// Read one out of the properties a link global was announced with, or
    /// `None` for one that did not name both of its ends.
    pub(crate) fn from_props(id: GlobalId, props: &Properties) -> Option<Self> {
        let get = |key| props.get(key).and_then(|v| str::parse::<GlobalId>(v).ok());

        Some(Self {
            id,
            output_node: get(prop::LINK_OUTPUT_NODE)?,
            output_port: get(prop::LINK_OUTPUT_PORT)?,
            input_node: get(prop::LINK_INPUT_NODE)?,
            input_port: get(prop::LINK_INPUT_PORT)?,
        })
    }

    /// The port at the far end of this link from `port`, or `None` if the link
    /// does not touch it at all.
    #[inline]
    pub fn peer_of(&self, port: GlobalId) -> Option<GlobalId> {
        match port {
            _ if port == self.output_port => Some(self.input_port),
            _ if port == self.input_port => Some(self.output_port),
            _ => None,
        }
    }

    /// Whether this link joins exactly these two ports, in either order.
    #[inline]
    pub fn joins(&self, a: GlobalId, b: GlobalId) -> bool {
        self.peer_of(a) == Some(b)
    }
}

#[cfg(test)]
mod tests {
    use protocol::{Properties, prop};

    use super::GraphPort;
    use crate::GlobalId;

    fn port(format: Option<&str>) -> GraphPort {
        let mut props = Properties::new();

        if let Some(format) = format {
            props.insert(prop::FORMAT_DSP, format);
        }

        GraphPort {
            id: GlobalId::new(1),
            node: GlobalId::new(1),
            port_index: crate::PortId::new(0),
            direction: crate::Direction::Input,
            props,
        }
    }

    /// **What the patchbay lists is what livemix can carry**, which is audio and
    /// MIDI and nothing else.
    ///
    /// This is the test the bug wanted. The filter read "is it audio", so every
    /// keyboard and every control surface was left out of the one window that
    /// exists to find them in: a MIDI channel could be made and never wired to
    /// anything, and a device could never be named on the settings page, because
    /// the list it is chosen from is built from what is published here.
    #[test]
    fn a_port_livemix_can_carry_is_audio_or_midi() {
        assert!(port(Some("32 bit float mono audio")).is_signal());
        assert!(port(Some("8 bit raw midi")).is_signal());
        assert!(port(Some("8 bit raw UMP")).is_signal());

        // And nothing else is. A control port is a parameter somebody automates
        // and a video port is a picture; a desk can be wired to neither.
        assert!(!port(Some("32 bit float mono control")).is_signal());
        assert!(!port(Some("32 bit raw video")).is_signal());
        assert!(!port(None).is_signal());
    }

    /// The two are told apart as well as let in, since what a port carries
    /// decides which of a strip's two shapes it can be wired to.
    #[test]
    fn audio_and_midi_are_told_apart() {
        assert!(port(Some("32 bit float mono audio")).is_audio());
        assert!(!port(Some("32 bit float mono audio")).is_midi());

        assert!(port(Some("8 bit raw midi")).is_midi());
        assert!(!port(Some("8 bit raw midi")).is_audio());
    }
}
