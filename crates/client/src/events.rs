use alloc::string::String;

use protocol::id::Param;

use crate::{ClientNodeId, Direction, GlobalId, GraphLinkObjectId, LinkState, NodeState, PortId};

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
    GraphLink(GraphLinkObjectId),
}

/// An event produced by a stream about things which might interest a client
/// implementation.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum StreamEvent {
    Started,
    Process(ClientNodeId),
    ObjectCreated(ObjectKind),
    UpdateProperties(UpdatePropertiesEvent),
    SetNodeParam(SetNodeParamEvent),
    RemoveNodeParam(RemoveNodeParamEvent),
    SetPortParam(SetPortParamEvent),
    RemovePortParam(RemovePortParamEvent),
    GraphNodeAdded(GlobalId),
    GraphNodeRemoved(GlobalId),
    GraphPortAdded(GlobalId),
    GraphPortRemoved(GlobalId),
    GraphPortLatencyChanged(GlobalId),
    GraphConnectionAdded(GlobalId),
    GraphConnectionRemoved(GlobalId),
    GraphLinkCreated {
        object: GraphLinkObjectId,
        id: GlobalId,
    },
    GraphLinkRemoved {
        object: GraphLinkObjectId,
    },
    GraphLinkFailed {
        object: GraphLinkObjectId,
        error: String,
    },
    /// A link this client created changed state.
    GraphLinkState {
        object: GraphLinkObjectId,
        state: LinkState,
        error: Option<String>,
    },
    /// A node watched with [`crate::Stream::watch_node_props`] changed state.
    GraphNodeState {
        id: GlobalId,
        state: NodeState,
    },
    /// A link somebody else made, watched with
    /// [`crate::Stream::watch_connection_state`], changed state.
    GraphConnectionState {
        id: GlobalId,
        state: LinkState,
    },
    GraphSettingsChanged,
    /// Where some stream asks to be linked may have changed: a watched node's
    /// properties arrived or changed, or the default metadata moved a stream.
    GraphTargetsChanged,
}
