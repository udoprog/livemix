use alloc::string::String;

use protocol::id::Param;

use crate::{ClientNodeId, Direction, GlobalId, GraphLinkObjectId, PortId};

/// An event indicating that properties of a client node have been updated on
/// the server.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct UpdatePropertiesEvent {
    pub node_id: ClientNodeId,
}

/// A parameter for a client node has been set.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SetNodeParamEvent {
    pub node_id: ClientNodeId,
    pub param: Param,
}

/// A parameter for the port of a client node has been set.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct RemoveNodeParamEvent {
    pub node_id: ClientNodeId,
    pub param: Param,
}

/// A parameter for the port of a client node has been set.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SetPortParamEvent {
    pub node_id: ClientNodeId,
    pub direction: Direction,
    pub port_id: PortId,
    pub param: Param,
}

/// A parameter for the port of a client node has been removed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct RemovePortParamEvent {
    pub node_id: ClientNodeId,
    pub direction: Direction,
    pub port_id: PortId,
    pub param: Param,
}

/// A kind of object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ObjectKind {
    Node(ClientNodeId),
    /// A PipeWire link object created by this client.
    GraphLink(GraphLinkObjectId),
}

/// An event produced by a stream about things which might interest a client
/// implementation.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum StreamEvent {
    /// The stream has been configured.
    Started,
    Process(ClientNodeId),
    ObjectCreated(ObjectKind),
    UpdateProperties(UpdatePropertiesEvent),
    SetNodeParam(SetNodeParamEvent),
    RemoveNodeParam(RemoveNodeParamEvent),
    SetPortParam(SetPortParamEvent),
    RemovePortParam(RemovePortParamEvent),
    /// An external node appeared in the PipeWire graph.
    GraphNodeAdded(GlobalId),
    /// An external node disappeared from the PipeWire graph.
    GraphNodeRemoved(GlobalId),
    /// A port appeared in the PipeWire graph (external or one of our own).
    GraphPortAdded(GlobalId),
    /// A port disappeared from the PipeWire graph.
    GraphPortRemoved(GlobalId),
    /// A link appeared in the PipeWire graph, whoever asked for it.
    ///
    /// Every link, including this client's own — which is what tells this apart
    /// from [`StreamEvent::GraphLinkCreated`], a handle *this* client is holding
    /// coming back bound. Read the pair it joins with
    /// [`Stream::graph_connections`], and ask [`Stream::is_own_graph_link`]
    /// which of the two kinds it is.
    ///
    /// [`Stream::graph_connections`]: crate::Stream::graph_connections
    /// [`Stream::is_own_graph_link`]: crate::Stream::is_own_graph_link
    GraphConnectionAdded(GlobalId),
    /// A link disappeared from the PipeWire graph, whoever took it down.
    GraphConnectionRemoved(GlobalId),
    /// A link we created has been bound to a global id.
    GraphLinkCreated {
        /// The local handle of the created link.
        object: GraphLinkObjectId,
        /// The global id the link was bound to.
        id: GlobalId,
    },
    /// A link we created has been removed from the graph.
    GraphLinkRemoved {
        /// The local handle of the removed link.
        object: GraphLinkObjectId,
    },
    /// A link we asked for was **refused**, and so never existed.
    ///
    /// Distinct from [`StreamEvent::GraphLinkRemoved`], which is a link that
    /// was made and has since gone. This one never bound, so nothing will ever
    /// report it as going: without this event the handle stands for a link that
    /// is not there and never will be, and the owner goes on believing it made
    /// one. The daemon refuses for reasons that pass — a node suspended
    /// mid-reconfigure, ports that have not settled — so what is wanted is to
    /// forget the handle and ask again when the graph next moves.
    GraphLinkFailed {
        /// The local handle of the refused link.
        object: GraphLinkObjectId,
        /// What the daemon said, for the log.
        error: String,
    },
    /// The daemon's graph settings changed: its quantum, its rate, or the
    /// values either is being forced to.
    ///
    /// Emitted for a change made by anyone, including this client, and once per
    /// key when the settings object is first bound. Read the new values with
    /// [`Stream::graph_settings`].
    ///
    /// [`Stream::graph_settings`]: crate::Stream::graph_settings
    GraphSettingsChanged,
}
