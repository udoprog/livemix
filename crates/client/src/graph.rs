//! Model of the live PipeWire graph as observed through the registry, plus the
//! identifier for link objects created by this client.

use protocol::{Properties, prop};

use crate::{Direction, GlobalId, PortId};

/// Identifier for a PipeWire link object created by this client.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct GraphLinkObjectId(u32);

impl GraphLinkObjectId {
    /// Construct a new identifier from a raw `u32`.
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
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct GraphNode {
    pub id: GlobalId,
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
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct GraphPort {
    /// Playback latency read from this port, before aggregation across links.
    pub latency: Option<protocol::param::Latency>,
    pub id: GlobalId,
    pub node: GlobalId,
    pub port_index: PortId,
    pub direction: Direction,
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
    #[inline]
    pub fn is_midi(&self) -> bool {
        self.props
            .get(prop::FORMAT_DSP)
            .is_some_and(|f| f.contains("midi") || f.contains("UMP"))
    }

    /// Whether livemix carries what this port carries at all.
    #[inline]
    pub fn is_signal(&self) -> bool {
        self.is_audio() || self.is_midi()
    }
}

/// A link observed in the PipeWire graph: two ports somebody joined, whoever
/// that was.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct GraphConnection {
    pub asynchronous: bool,
    pub id: GlobalId,
    pub output_node: GlobalId,
    pub output_port: GlobalId,
    pub input_node: GlobalId,
    pub input_port: GlobalId,
}

impl GraphConnection {
    /// Read one out of the properties a link global was announced with, or
    /// `None` for one that did not name both of its ends.
    pub(crate) fn from_props(id: GlobalId, props: &Properties) -> Option<Self> {
        let get = |key| props.get(key).and_then(|v| str::parse::<GlobalId>(v).ok());

        Some(Self {
            asynchronous: props.get("link.async") == Some("true"),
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
            latency: None,
            id: GlobalId::new(1),
            node: GlobalId::new(1),
            port_index: crate::PortId::new(0),
            direction: crate::Direction::Input,
            props,
        }
    }

    /// **What the patchbay lists is what livemix can carry**, which is audio and
    /// MIDI and nothing else.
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

/// Where a link stands, as the daemon reports it (`pw_link_state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkState {
    Error,
    Unlinked,
    Init,
    Negotiating,
    Allocating,
    Paused,
    Active,
}

impl LinkState {
    /// The state a raw `pw_link_state` names; anything unknown counts as an
    /// error.
    pub fn from_raw(raw: i32) -> Self {
        match raw {
            -1 => Self::Unlinked,
            0 => Self::Init,
            1 => Self::Negotiating,
            2 => Self::Allocating,
            3 => Self::Paused,
            4 => Self::Active,
            _ => Self::Error,
        }
    }

    /// Whether the link has a format and buffers, so data can cross it.
    pub fn is_flowing(self) -> bool {
        matches!(self, Self::Paused | Self::Active)
    }
}

/// Where a node stands, as the daemon reports it (`pw_node_state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeState {
    Error,
    Creating,
    Suspended,
    Idle,
    Running,
}

impl NodeState {
    /// The state a raw `pw_node_state` names; anything unknown counts as an
    /// error.
    pub fn from_raw(raw: u32) -> Self {
        match raw as i32 {
            0 => Self::Creating,
            1 => Self::Suspended,
            2 => Self::Idle,
            3 => Self::Running,
            _ => Self::Error,
        }
    }
}
