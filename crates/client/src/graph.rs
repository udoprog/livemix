//! Model of the live PipeWire graph as observed through the registry, plus the
//! identifier for link objects created by this client.

use alloc::string::String;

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
    #[inline]
    pub(crate) fn new(id: u32) -> Self {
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
    /// The global id of the node.
    pub id: GlobalId,
    /// The `node.name` property, if present.
    pub name: Option<String>,
    /// The `node.description` property, if present.
    pub description: Option<String>,
    /// The `object.path` property, if present.
    pub object_path: Option<String>,
}

/// A port observed in the PipeWire graph.
///
/// This covers both external ports and the ports belonging to our own
/// client-nodes (once the server has echoed them back through the registry).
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
    /// The `port.name` property, if present.
    pub name: Option<String>,
    /// The `port.alias` property, if present.
    pub alias: Option<String>,
    /// The `format.dsp` property (e.g. `"32 bit float mono audio"`), if present.
    /// Distinguishes audio ports from MIDI/other media.
    pub format_dsp: Option<String>,
    /// The `audio.channel` property (e.g. `"FL"`), if present. Only audio ports
    /// carry this.
    pub audio_channel: Option<String>,
}

impl GraphPort {
    /// Whether this is an audio port, as opposed to MIDI/video/control.
    #[inline]
    pub fn is_audio(&self) -> bool {
        self.format_dsp
            .as_deref()
            .is_some_and(|f| f.contains("audio"))
            || self.audio_channel.is_some()
    }
}
