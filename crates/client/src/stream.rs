use core::mem;
use core::sync::atomic::AtomicBool;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};

use alloc::borrow::ToOwned;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use anyhow::{Context, Result, anyhow, bail, ensure};
use pod::{Fd, Object, Pod, Slice, Struct};
use protocol::consts::{self, Activation, Direction};
use protocol::ffi;
use protocol::flags;
use protocol::id;
use protocol::ids::IdSet;
use protocol::op::{
    self, ClientEvent, ClientNodeEvent, CoreEvent, MetadataEvent, NodeEvent, RegistryEvent,
};
use protocol::types::Header;
use protocol::{Connection, Properties, prop};
use slab::Slab;
use system::{ChangeInterest, EventFd, Interest, Poll, PollEvent, RecvBuf, Token};
use tracing::Level;

use crate::activation::PeerActivation;
use crate::buffer::{self, Buffer};
use crate::events::{self, ObjectKind, StreamEvent};
use crate::ports::{MixIo, PortMixInner, PortParam};
use crate::ptr::{atomic, volatile};
use crate::settings::{self, GraphSettings};
use crate::utils;
use crate::{
    Buffers, Client, ClientNode, ClientNodeId, ClientNodes, GlobalId, GraphConnection,
    GraphLinkObjectId, GraphNode, GraphPort, LinkState, LocalId, Memory, MixId, NodeState, PortId,
    Ports,
};

/// The most buffers, metas and data blocks one `use_buffers` message may
/// announce for a port.
const MAX_BUFFERS: u32 = 32;
const MAX_METAS: u32 = 16;

/// The bit of a node info's change mask saying its properties are included.
const NODE_CHANGE_MASK_PROPS: u64 = 1 << 3;
/// The bit of a node info's change mask saying its state is included.
const NODE_CHANGE_MASK_STATE: u64 = 1 << 2;
/// The bit of a link info's change mask saying its state is included.
const LINK_CHANGE_MASK_STATE: u64 = 1 << 0;
/// The op of a link's info event.
const LINK_EVENT_INFO: u8 = 0;
/// The link interface version bound to watch a link somebody else made.
const LINK_VERSION: u32 = 3;
const MAX_DATAS: usize = 8;

const CREATE_CLIENT_NODE: i32 = 0x2000;
const GET_REGISTRY_SYNC: i32 = 0x1000;

/// The local connection state.
pub struct Stream {
    c: Client,
    connection_added: bool,
    connection_token: Token,
    core: CoreState,
    client: ClientState,
    registry: Option<LocalId>,
    settings_metadata: Option<LocalId>,
    settings: GraphSettings,
    default_metadata: Option<LocalId>,
    metadata_targets: BTreeMap<GlobalId, MetadataTarget>,
    node_info: BTreeMap<GlobalId, Properties>,
    node_states: BTreeMap<GlobalId, NodeState>,
    connection_states: BTreeMap<GlobalId, LinkState>,
    registries: Slab<RegistryEntry>,
    id_to_registry: BTreeMap<GlobalId, usize>,
    factories: BTreeMap<String, usize>,
    globals: GlobalMap,
    client_nodes: ClientNodes,
    local_id_to_kind: BTreeMap<LocalId, Kind>,
    graph_nodes: BTreeMap<GlobalId, GraphNode>,
    graph_ports: BTreeMap<GlobalId, GraphPort>,
    graph_connections: BTreeMap<GlobalId, GraphConnection>,
    node_by_name: HashMap<String, GlobalId>,
    own_port_globals: HashMap<(ClientNodeId, crate::Direction, PortId), GlobalId>,
    created_links: HashMap<GraphLinkObjectId, CreatedLink>,
    link_globals: BTreeMap<GlobalId, GraphLinkObjectId>,
    next_link_object: u32,
    has_header: bool,
    header: Header,
    ids: IdSet,
    tokens: IdSet,
    process_set: IdSet,
    read_to_client: HashMap<Token, ClientNodeId>,
    write_to_client: HashMap<Token, ClientNodeId>,
    fds: VecDeque<Option<OwnedFd>>,
    ops: VecDeque<Op>,
    memory: Memory,
    add_interest: VecDeque<(RawFd, Token, Interest)>,
    modify_interest: VecDeque<(RawFd, Token, Interest)>,
    remove_interest: VecDeque<EventFd>,
}

// SAFETY: Sending the stream across threads is not an issue.
unsafe impl Send for Stream {}

impl Stream {
    pub fn new(connection: Connection, props: Properties) -> Result<Self> {
        let mut ids = IdSet::new();

        // Well-known identifiers.
        ids.set(consts::CORE_ID);
        ids.set(consts::CLIENT_ID);

        let client = ClientState {
            id: GlobalId::INVALID,
            props,
        };

        let mut tokens = IdSet::new();
        let connection_token = Token::new(tokens.alloc().context("no more tokens")? as u64);

        Ok(Self {
            c: Client::new(connection),
            connection_added: false,
            connection_token,
            core: CoreState::default(),
            client,
            registry: None,
            settings_metadata: None,
            settings: GraphSettings::default(),
            default_metadata: None,
            metadata_targets: BTreeMap::new(),
            node_info: BTreeMap::new(),
            node_states: BTreeMap::new(),
            connection_states: BTreeMap::new(),
            registries: Slab::new(),
            id_to_registry: BTreeMap::new(),
            factories: BTreeMap::new(),
            globals: GlobalMap::new(),
            client_nodes: ClientNodes::new(),
            local_id_to_kind: BTreeMap::new(),
            graph_nodes: BTreeMap::new(),
            graph_ports: BTreeMap::new(),
            graph_connections: BTreeMap::new(),
            node_by_name: HashMap::new(),
            own_port_globals: HashMap::new(),
            created_links: HashMap::new(),
            link_globals: BTreeMap::new(),
            next_link_object: 0,
            has_header: false,
            header: Header::default(),
            ids,
            tokens,
            process_set: IdSet::new(),
            read_to_client: HashMap::new(),
            write_to_client: HashMap::new(),
            fds: VecDeque::with_capacity(16),
            ops: VecDeque::from([Op::CoreHello]),
            memory: Memory::new(),
            add_interest: VecDeque::new(),
            remove_interest: VecDeque::new(),
            modify_interest: VecDeque::new(),
        })
    }

    /// Get a node.
    #[inline]
    pub fn node(&self, node_id: ClientNodeId) -> Result<&ClientNode> {
        self.client_nodes.get(node_id)
    }

    /// Get a mutable node.
    #[inline]
    pub fn node_mut(&mut self, node_id: ClientNodeId) -> Result<&mut ClientNode> {
        self.client_nodes.get_mut(node_id)
    }

    /// Iterate over nodes.
    #[inline]
    pub fn nodes(&mut self) -> impl Iterator<Item = &ClientNode> {
        self.client_nodes.iter()
    }

    /// Iterate over nodes mutably.
    #[inline]
    pub fn nodes_mut(&mut self) -> impl Iterator<Item = &mut ClientNode> {
        self.client_nodes.iter_mut()
    }

    /// Say where every node this client owns stands in the graph's scheduling.
    pub fn report_scheduling(&mut self) {
        for node in self.client_nodes.iter() {
            node.report_scheduling();
        }
    }

    /// Allocate a unique token.
    #[inline]
    pub fn token(&mut self) -> Result<Token> {
        Ok(Token::new(
            self.tokens.alloc().context("no more tokens")? as u64
        ))
    }

    #[inline]
    pub fn add_interest(&mut self) -> Option<(RawFd, Token, Interest)> {
        if !self.connection_added {
            self.connection_added = true;
            return Some((self.c.as_raw_fd(), self.connection_token, self.c.interest()));
        }

        self.add_interest.pop_front()
    }

    #[inline]
    pub fn modify_interest(&mut self) -> Option<(RawFd, Token, Interest)> {
        if let ChangeInterest::Changed(interest) = self.c.modify_interest() {
            return Some((self.c.as_raw_fd(), self.connection_token, interest));
        }

        if let Some((fd, token, interest)) = self.modify_interest.pop_front() {
            return Some((fd, token, interest));
        }

        None
    }

    #[inline]
    /// Take one *named* node's pending process out of the set, answering
    /// whether it had one.
    pub fn take_process(&mut self, node: ClientNodeId) -> bool {
        let raw = node.into_u32();

        if !self.process_set.test(raw) {
            return false;
        }

        self.process_set.unset(raw);
        true
    }

    /// Trigger one of this client's own `node.trigger` nodes, the way
    /// `pw_impl_node_trigger` does for a node in-process. When that makes it
    /// runnable, its process is queued here as though its eventfd had fired,
    /// and [`Stream::run`] hands it out.
    pub fn trigger(&mut self, node: ClientNodeId) -> Result<bool> {
        if !self.client_nodes.get(node)?.trigger()? {
            return Ok(false);
        }

        self.process_set.set(node.into_u32());
        Ok(true)
    }

    pub fn node_updated(&mut self, node: ClientNodeId) {
        self.ops.push_back(Op::NodeUpdate {
            node_id: node,
            what: NodeUpdateWhat::None,
        });
    }

    #[tracing::instrument(skip(self))]
    fn process_operations(&mut self) -> Result<Option<StreamEvent>> {
        while let Some(op) = self.ops.pop_front() {
            tracing::trace!(?op);

            match op {
                Op::CoreHello => {
                    self.c.core_hello()?;
                    self.c.client_update_properties(&self.client.props)?;
                }
                Op::GetRegistry => {
                    let local_id =
                        LocalId::new(self.ids.alloc().context("ran out of identifiers")?);
                    self.c.core_get_registry(local_id)?;
                    self.local_id_to_kind.insert(local_id, Kind::Registry);
                    self.registry = Some(local_id);
                    self.c.core_sync(GET_REGISTRY_SYNC)?;
                }
                Op::BindSettings { id } => {
                    let Some(registry) = self.registry else {
                        tracing::warn!(?id, "No registry to bind the settings metadata through");
                        continue;
                    };

                    // One is enough. The daemon announces a single settings
                    // object, but a re-announcement must not leak a second proxy
                    // that would then report every property twice.
                    if self.settings_metadata.is_some() {
                        continue;
                    }

                    let local_id =
                        LocalId::new(self.ids.alloc().context("ran out of identifiers")?);

                    self.c.registry_bind(
                        registry,
                        id,
                        consts::INTERFACE_METADATA,
                        consts::METADATA_VERSION,
                        local_id,
                    )?;

                    self.local_id_to_kind.insert(local_id, Kind::Metadata);
                    // A registry bind is answered with properties rather than
                    // with a bound id, so the mapping this object is cleaned up
                    // through has to be recorded here.
                    self.globals.insert(local_id, id);
                    self.settings_metadata = Some(local_id);
                    tracing::debug!(?id, ?local_id, "Bound graph settings");

                    // Being able to write the settings at all is itself news,
                    // and it is news even for a daemon that then reports no key
                    // this client tracks.
                    self.note_graph_settings_changed();
                }
                Op::BindDefault { id } => {
                    let Some(registry) = self.registry else {
                        tracing::warn!(?id, "No registry to bind the default metadata through");
                        continue;
                    };

                    if self.default_metadata.is_some() {
                        continue;
                    }

                    let local_id =
                        LocalId::new(self.ids.alloc().context("ran out of identifiers")?);

                    self.c.registry_bind(
                        registry,
                        id,
                        consts::INTERFACE_METADATA,
                        consts::METADATA_VERSION,
                        local_id,
                    )?;

                    self.local_id_to_kind
                        .insert(local_id, Kind::DefaultMetadata);
                    self.globals.insert(local_id, id);
                    self.default_metadata = Some(local_id);
                    tracing::debug!(?id, ?local_id, "Bound default metadata");
                }
                Op::GraphSettingsChanged => {
                    return Ok(Some(StreamEvent::GraphSettingsChanged));
                }
                Op::GraphTargetsChanged => {
                    return Ok(Some(StreamEvent::GraphTargetsChanged));
                }
                Op::CoreStarted => {
                    return Ok(Some(StreamEvent::Started));
                }
                Op::Pong { id, seq } => {
                    self.c.core_pong(id, seq)?;
                }
                Op::ObjectCreated { kind } => {
                    return Ok(Some(StreamEvent::ObjectCreated(kind)));
                }
                Op::NodeUpdate { node_id, what } => {
                    // **An op queued for a node that has since been destroyed is
                    // simply spent.** Every one of these is written into the
                    // queue while the node is there and read after whatever else
                    // was in front of it, so a node destroyed in between — which
                    // is what toggling a port off its own node does — leaves one
                    // behind naming nothing. There is no longer anything to tell
                    // the server, and the destruction itself has already been
                    // sent; refusing was an error that took the audio thread
                    // with it.
                    let Ok(node) = self.client_nodes.get_mut(node_id) else {
                        tracing::trace!(?node_id, "Node update for a node that has gone");
                        continue;
                    };

                    if node.take_modified() {
                        self.c.client_node_update(
                            node.id,
                            node.max_input_ports,
                            node.max_output_ports,
                            &mut node.props,
                            &node.params,
                        )?;
                    }

                    let mut removed = Vec::new();

                    for (direction, port_id) in node.ports.removed() {
                        self.c.client_node_port_destroy(
                            node.id,
                            direction.to_protocol(),
                            port_id,
                        )?;

                        removed.push((direction, port_id));
                    }

                    for (direction, port_id) in removed {
                        let port = node.ports.get_mut(direction, port_id)?;
                        port.free_with(&mut self.memory);
                        node.ports.recycle(direction, port_id);
                    }

                    for port in node.ports.iter_mut() {
                        if port.destroyed {
                            continue;
                        }

                        if !port.is_modified() {
                            continue;
                        }

                        self.c.client_node_port_update(
                            node.id,
                            port.direction.to_protocol(),
                            port.id,
                            &mut port.props,
                            &mut port.params,
                        )?;
                    }

                    let ev = match what {
                        NodeUpdateWhat::None => {
                            continue;
                        }
                        NodeUpdateWhat::Properties => {
                            StreamEvent::UpdateProperties(events::UpdatePropertiesEvent { node_id })
                        }
                        NodeUpdateWhat::SetNodeParam(param) => {
                            StreamEvent::SetNodeParam(events::SetNodeParamEvent { node_id, param })
                        }
                        NodeUpdateWhat::RemoveNodeParam(param) => {
                            StreamEvent::RemoveNodeParam(events::RemoveNodeParamEvent {
                                node_id,
                                param,
                            })
                        }
                        NodeUpdateWhat::SetPortParam(direction, port_id, param) => {
                            StreamEvent::SetPortParam(events::SetPortParamEvent {
                                node_id,
                                direction: from_protocol(direction)?,
                                port_id,
                                param,
                            })
                        }
                        NodeUpdateWhat::RemovePortParam(direction, port_id, param) => {
                            StreamEvent::RemovePortParam(events::RemovePortParamEvent {
                                node_id,
                                direction: from_protocol(direction)?,
                                port_id,
                                param,
                            })
                        }
                    };

                    return Ok(Some(ev));
                }
                Op::NodeStart { node_id } => {
                    let Ok(node) = self.client_nodes.get_mut(node_id) else {
                        tracing::trace!(?node_id, "Start for a node that has gone");
                        continue;
                    };

                    let Some(a) = &mut node.activation else {
                        continue;
                    };

                    let was_inactive = unsafe {
                        atomic!(a, status)
                            .compare_exchange(Activation::INACTIVE, Activation::FINISHED)
                    };

                    if was_inactive {
                        let server_version = unsafe { volatile!(a, server_version).read() };
                        let client_version = unsafe { volatile!(a, client_version).read() };
                        tracing::trace!(server_version, client_version, "Starting node");
                    }
                }
                Op::NodeSuspend { node_id } | Op::NodePause { node_id } => {
                    let Ok(node) = self.client_nodes.get_mut(node_id) else {
                        tracing::trace!(?node_id, "Pause for a node that has gone");
                        continue;
                    };

                    if let Some(a) = &mut node.activation {
                        unsafe { atomic!(a, status).store(Activation::INACTIVE) };
                    } else {
                        tracing::error!(
                            ?node_id,
                            "Cannot pause node, missing activation for client"
                        );
                    }
                }
                Op::NodeReadInterest { node_id } => {
                    self.node_read_interest(node_id)?;
                }
                Op::GraphNodeAdded { id } => {
                    return Ok(Some(StreamEvent::GraphNodeAdded(id)));
                }
                Op::GraphNodeRemoved { id } => {
                    return Ok(Some(StreamEvent::GraphNodeRemoved(id)));
                }
                Op::GraphPortLatencyChanged { id } => {
                    return Ok(Some(StreamEvent::GraphPortLatencyChanged(id)));
                }
                Op::GraphPortAdded { id } => {
                    return Ok(Some(StreamEvent::GraphPortAdded(id)));
                }
                Op::GraphPortRemoved { id } => {
                    return Ok(Some(StreamEvent::GraphPortRemoved(id)));
                }
                Op::GraphConnectionAdded { id } => {
                    return Ok(Some(StreamEvent::GraphConnectionAdded(id)));
                }
                Op::GraphConnectionRemoved { id } => {
                    return Ok(Some(StreamEvent::GraphConnectionRemoved(id)));
                }
                Op::GraphLinkCreated { object, id } => {
                    return Ok(Some(StreamEvent::GraphLinkCreated { object, id }));
                }
                Op::GraphLinkRemoved { object } => {
                    return Ok(Some(StreamEvent::GraphLinkRemoved { object }));
                }
                Op::GraphLinkFailed { object, error } => {
                    return Ok(Some(StreamEvent::GraphLinkFailed { object, error }));
                }
                Op::GraphLinkState {
                    object,
                    state,
                    error,
                } => {
                    return Ok(Some(StreamEvent::GraphLinkState {
                        object,
                        state,
                        error,
                    }));
                }
                Op::GraphNodeState { id, state } => {
                    return Ok(Some(StreamEvent::GraphNodeState { id, state }));
                }
                Op::GraphConnectionState { id, state } => {
                    return Ok(Some(StreamEvent::GraphConnectionState { id, state }));
                }
            }
        }

        Ok(None)
    }

    #[tracing::instrument(skip(self, recv))]
    fn process_messages(&mut self, recv: &mut RecvBuf) -> Result<bool> {
        if !self.has_header
            && let Some(h) = recv.read::<Header>()
        {
            self.header = h;
            self.has_header = true;
        }

        if !self.has_header {
            return Ok(false);
        }

        if (self.header.n_fds() as usize) > self.fds.len() {
            return Ok(false);
        }

        let Some(pod) = frame(recv, &self.header)? else {
            return Ok(false);
        };

        let st = pod.read_struct()?;

        let result = match self.header.id() {
            consts::CORE_ID => self.core(st),
            consts::CLIENT_ID => self.client(st),
            _ => self.dynamic(st),
        };

        if self.header.n_fds() > 0 {
            let n_fds = self.header.n_fds() as usize;

            ensure!(
                n_fds <= self.fds.len(),
                "Header specifies more file descriptors ({n_fds}) than is stored ({})",
                self.fds.len()
            );

            if n_fds > 0 {
                for fd in self.fds.drain(..n_fds).flatten() {
                    tracing::warn!("Closing unused file descriptor: {fd:?}");
                }

                tracing::trace!(n_fds, fds_after = ?self.fds, "Freed file descriptors");
            }
        }

        self.has_header = false;
        result?;
        Ok(true)
    }

    /// Process client.
    #[tracing::instrument(skip(self, poll, recv))]
    pub fn run(&mut self, poll: &Poll, recv: &mut RecvBuf) -> Result<Option<StreamEvent>> {
        loop {
            if let Some(ev) = self.process_operations()? {
                return Ok(Some(ev));
            }

            if !self.process_messages(recv)? {
                break;
            }
        }

        if let Some(raw_id) = self.process_set.take_next() {
            return Ok(Some(StreamEvent::Process(ClientNodeId::new(raw_id))));
        }

        self.sync_interest(poll)?;
        Ok(None)
    }

    /// Put every interest this stream has changed into the poll set.
    pub fn sync_interest(&mut self, poll: &Poll) -> Result<()> {
        // Before the additions, so a token freed by a destroyed node and handed
        // straight back out cannot be registered and then unregistered in one
        // pass.
        while let Some(fd) = self.remove_interest.pop_front() {
            tracing::trace!(fd = ?fd.as_raw_fd(), "Removing interest");
            poll.remove(fd.as_raw_fd())?;
            // And closed here, once the kernel has let go of it and not before.
            drop(fd);
        }

        while let Some((fd, token, interest)) = self.add_interest() {
            if cfg!(debug_assertions) {
                let is_non_blocking = utils::is_nonblocking(fd)?;

                ensure!(
                    is_non_blocking,
                    "File descriptor {fd:?} is not non-blocking"
                );
            }

            tracing::trace!(?fd, ?token, ?interest, "Adding interest");
            poll.add(fd, token, interest)?;
        }

        while let Some((fd, token, interest)) = self.modify_interest() {
            tracing::trace!(?fd, ?token, ?interest, "Modifying interest");
            poll.modify(fd, token, interest)?;
        }

        Ok(())
    }

    #[tracing::instrument(skip(self))]
    pub fn drive(&mut self, recv: &mut RecvBuf, e: PollEvent) -> Result<()> {
        if e.token == self.connection_token {
            tracing::trace!(?e.interest, "connection");

            if e.interest.is_read() {
                let mut fds = [0; 32];

                let n_fds = self
                    .c
                    .recv_with_fds(recv, &mut fds[..])
                    .context("receive error")?;

                for (i, fd) in fds.into_iter().take(n_fds).enumerate() {
                    let fd = if fd == -1 {
                        tracing::error!("Received file descriptor #{i} is invalid -1");
                        None
                    } else {
                        // SAFETY: We assume the received file descriptors are valid.
                        Some(unsafe { OwnedFd::from_raw_fd(fd) })
                    };

                    self.fds.push_back(fd);
                }
            }

            if e.interest.is_write() {
                self.c.send()?;
            }

            return Ok(());
        }

        if e.interest.is_read() {
            self.handle_read(e.token)?;
            return Ok(());
        }

        Ok(())
    }

    /// Handle read on custom token.
    #[tracing::instrument(skip(self, token))]
    pub fn handle_read(&mut self, token: Token) -> Result<()> {
        let Some(node_id) = self.read_to_client.get(&token) else {
            tracing::warn!(?token, "Got read for unknown token");
            return Ok(());
        };

        let node = self.client_nodes.get_mut(*node_id)?;

        let Some(read_fd) = &node.read_fd else {
            bail!("No read file descriptor for client");
        };

        if read_fd.read()? > 0 {
            self.process_set.set(node_id.into_u32());
        }

        Ok(())
    }

    /// Take a file descriptor from the stored range.
    fn take_fd(&mut self, fd: Fd) -> Result<Option<OwnedFd>> {
        if fd.fd() < 0 {
            return Ok(None);
        }

        let Ok(index) = usize::try_from(fd.fd()) else {
            bail!("Received file descriptor with invalid index: {fd:?}");
        };

        if index >= self.header.n_fds() as usize {
            bail!(
                "Received file descriptor out of range 0-{}: {fd:?}",
                self.header.n_fds()
            );
        }

        let Some(fd) = self.fds.get_mut(index) else {
            bail!(
                "Received file descriptor not in stored range 0-{}: {fd:?}",
                self.fds.len()
            );
        };

        let Some(fd) = fd.take() else {
            bail!("Received file descriptor already used: {fd:?}");
        };

        Ok(Some(fd))
    }

    /// Set a client node as active.
    pub fn client_node_set_active(&mut self, node_id: ClientNodeId, active: bool) -> Result<()> {
        let node = self.client_nodes.get(node_id)?;
        self.c.client_node_set_active(node.id, active)?;
        Ok(())
    }

    /// Ask the server for an object, answering what it is.
    #[tracing::instrument(skip_all, ret(level = Level::TRACE))]
    pub fn create_object(&mut self, kind: &str, props: &Properties) -> Result<ObjectKind> {
        let Some(entry) = self
            .factories
            .get(kind)
            .and_then(|&id| self.registries.get(id))
        else {
            bail!("No factory for {kind}");
        };

        let Some(type_name) = entry.props.get("factory.type.name") else {
            bail!("No factory type name for {kind}");
        };

        let Some(version) = entry
            .props
            .get("factory.type.version")
            .and_then(|version| str::parse::<u32>(version).ok())
        else {
            bail!("No factory type version for {kind}");
        };

        let kind = match kind {
            "client-node" => {
                let new_id = LocalId::new(self.ids.alloc().context("ran out of identifiers")?);

                self.c
                    .core_create_object(kind, type_name, version, new_id, props)?;

                let ports = Ports::new();

                let write_token = Token::new(self.tokens.alloc().context("no more tokens")? as u64);
                let read_token = Token::new(self.tokens.alloc().context("no more tokens")? as u64);

                let node_id = self.client_nodes.insert(ClientNode::new(
                    new_id,
                    ports,
                    write_token,
                    read_token,
                )?);

                self.local_id_to_kind
                    .insert(new_id, Kind::ClientNode(node_id));

                ObjectKind::Node(node_id)
            }
            kind => {
                bail!("Unsupported object kind: {kind}");
            }
        };

        self.ops.push_back(Op::ObjectCreated { kind });
        Ok(kind)
    }

    /// Iterate over external nodes observed in the graph.
    pub fn graph_nodes(&self) -> impl Iterator<Item = &GraphNode> {
        self.graph_nodes.values()
    }

    /// Iterate over ports observed in the graph (external and our own).
    pub fn graph_ports(&self) -> impl Iterator<Item = &GraphPort> {
        self.graph_ports.values()
    }

    /// Look up a graph node by its global id.
    pub fn graph_node(&self, id: GlobalId) -> Option<&GraphNode> {
        self.graph_nodes.get(&id)
    }

    /// Look up a graph port by its global id.
    pub fn graph_port(&self, id: GlobalId) -> Option<&GraphPort> {
        self.graph_ports.get(&id)
    }

    /// Iterate over every link observed in the graph, whoever made it.
    pub fn graph_connections(&self) -> impl Iterator<Item = &GraphConnection> {
        self.graph_connections.values()
    }

    /// Whether this client is the one that asked for the link with this global
    /// id.
    #[inline]
    pub fn is_own_graph_link(&self, id: GlobalId) -> bool {
        self.link_globals.contains_key(&id)
    }

    /// Resolve an external endpoint by its `node.name` and `port.name` to the
    /// global ids of every matching (owning node, port) pair.
    pub fn resolve_external_ports(
        &self,
        node_name: &str,
        port_name: &str,
    ) -> Vec<(GlobalId, GlobalId)> {
        let mut matches = Vec::new();

        for port in self.graph_ports.values() {
            if port.name() != Some(port_name) {
                continue;
            }

            let Some(node) = self.graph_nodes.get(&port.node) else {
                continue;
            };

            if node.name() == Some(node_name) {
                matches.push((port.node, port.id));
            }
        }

        matches
    }

    /// Resolve one of our own client-node ports to its global id, if the server
    /// has echoed it back through the registry yet. Direction is required because
    /// input and output ports have independent index spaces.
    pub fn own_port_global(
        &self,
        node: ClientNodeId,
        direction: crate::Direction,
        port: PortId,
    ) -> Option<GlobalId> {
        self.own_port_globals.get(&(node, direction, port)).copied()
    }

    /// Get the global id of one of our own client-nodes, if it has been bound.
    pub fn node_global(&self, node: ClientNodeId) -> Option<GlobalId> {
        let local_id = self.client_nodes.get(node).ok()?.id;
        self.globals.by_local(local_id)
    }

    /// Bind an external node to learn its full properties, which the registry
    /// only announces a few of, and its state. The properties are read with
    /// [`Stream::node_info`] once they arrive, announced by
    /// [`StreamEvent::GraphTargetsChanged`]; the state with
    /// [`Stream::node_state`], announced by [`StreamEvent::GraphNodeState`].
    pub fn watch_node_props(&mut self, node: GlobalId) -> Result<()> {
        if self.globals.by_global(node).is_some() || !self.graph_nodes.contains_key(&node) {
            return Ok(());
        }

        let Some(registry) = self.registry else {
            return Ok(());
        };

        let local = LocalId::new(self.ids.alloc().context("ran out of identifiers")?);
        self.c.registry_bind(
            registry,
            node,
            consts::INTERFACE_NODE,
            consts::NODE_VERSION,
            local,
        )?;
        self.local_id_to_kind.insert(local, Kind::NodeInfo(node));
        self.globals.insert(local, node);
        Ok(())
    }

    /// Follow where a link somebody else made stands: [`Stream::connection_state`],
    /// announced by [`StreamEvent::GraphConnectionState`]. A link this client
    /// made reports its state on its own.
    pub fn watch_connection_state(&mut self, link: GlobalId) -> Result<()> {
        if self.globals.by_global(link).is_some() || !self.graph_connections.contains_key(&link) {
            return Ok(());
        }

        let Some(registry) = self.registry else {
            return Ok(());
        };

        let local = LocalId::new(self.ids.alloc().context("ran out of identifiers")?);
        self.c
            .registry_bind(registry, link, consts::INTERFACE_LINK, LINK_VERSION, local)?;
        self.local_id_to_kind
            .insert(local, Kind::ConnectionInfo(link));
        self.globals.insert(local, link);
        Ok(())
    }

    /// Where a link watched with [`Stream::watch_connection_state`] stands, once
    /// its first info has arrived.
    pub fn connection_state(&self, link: GlobalId) -> Option<LinkState> {
        self.connection_states.get(&link).copied()
    }

    /// The full properties of a node watched with [`Stream::watch_node_props`].
    pub fn node_info(&self, node: GlobalId) -> Option<&Properties> {
        self.node_info.get(&node)
    }

    /// Where the default metadata says a stream is to be linked, by
    /// `target.object` or else the older `target.node`.
    pub fn metadata_target(&self, node: GlobalId) -> Option<&str> {
        let target = self.metadata_targets.get(&node)?;
        target.object.as_deref().or(target.node.as_deref())
    }

    /// Observe a connected external input port's playback latency separately
    /// from the merged latency PipeWire sends our output port.
    pub fn watch_port_latency(&mut self, port: GlobalId) -> Result<()> {
        if self.globals.by_global(port).is_some() || !self.graph_ports.contains_key(&port) {
            return Ok(());
        }
        let Some(registry) = self.registry else {
            return Ok(());
        };
        let local = LocalId::new(self.ids.alloc().context("ran out of identifiers")?);
        self.c
            .registry_bind(registry, port, consts::INTERFACE_PORT, 3, local)?;
        self.local_id_to_kind.insert(local, Kind::LatencyPort(port));
        self.globals.insert(local, port);
        self.c.port_subscribe_latency(local)?;
        Ok(())
    }

    /// The daemon's graph settings, as last reported.
    #[inline]
    pub fn graph_settings(&self) -> &GraphSettings {
        &self.settings
    }

    /// Whether the daemon's graph settings can be written at all: that is,
    /// whether its `settings` object has been bound.
    #[inline]
    pub fn can_force_graph_quantum(&self) -> bool {
        self.settings_metadata.is_some()
    }

    /// Ask the daemon to force every driver to `quantum` frames per cycle, or
    /// `None` to stop forcing one.
    pub fn force_graph_quantum(&mut self, quantum: Option<u32>) -> Result<bool> {
        let Some(id) = self.settings_metadata else {
            return Ok(false);
        };

        // Zero is how PipeWire spells "not forced"; removing the key would work
        // too, but a client that reads the settings back should see the same
        // shape `pw-metadata` leaves behind.
        let value = quantum.unwrap_or(0).to_string();

        self.c.metadata_set_property(
            id,
            settings::GRAPH,
            settings::CLOCK_FORCE_QUANTUM,
            None,
            Some(&value),
        )?;

        tracing::debug!(?quantum, "Forcing graph quantum");
        Ok(true)
    }

    /// Ask the daemon to force every driver to `rate` Hz, or `None` to stop
    /// forcing one.
    pub fn force_graph_rate(&mut self, rate: Option<u32>) -> Result<bool> {
        let Some(id) = self.settings_metadata else {
            return Ok(false);
        };

        let value = rate.unwrap_or(0).to_string();

        self.c.metadata_set_property(
            id,
            settings::GRAPH,
            settings::CLOCK_FORCE_RATE,
            None,
            Some(&value),
        )?;

        tracing::debug!(?rate, "Forcing graph rate");
        Ok(true)
    }

    /// Point a stream at a target in the session manager's default metadata,
    /// as a desktop mixer's move does: `target.object` for `node` set to the
    /// target's `object.serial`, or removed with `None`. Answers whether
    /// there was a default metadata object to write to.
    pub fn set_metadata_target(&mut self, node: GlobalId, serial: Option<&str>) -> Result<bool> {
        let Some(id) = self.default_metadata else {
            return Ok(false);
        };

        self.c.metadata_set_property(
            id,
            node.get(),
            "target.object",
            serial.map(|_| "Spa:Id"),
            serial,
        )?;

        tracing::debug!(?node, ?serial, "Set a stream's target");
        Ok(true)
    }

    /// Create a PipeWire link between two ports identified by their global ids.
    pub fn create_graph_link(
        &mut self,
        out_node: GlobalId,
        out_port: GlobalId,
        in_node: GlobalId,
        in_port: GlobalId,
    ) -> Result<GraphLinkObjectId> {
        let (type_name, version) = {
            let Some(entry) = self
                .factories
                .get("link-factory")
                .and_then(|&id| self.registries.get(id))
            else {
                bail!("No link-factory available");
            };

            let Some(type_name) = entry.props.get("factory.type.name") else {
                bail!("No factory type name for link-factory");
            };

            let Some(version) = entry
                .props
                .get("factory.type.version")
                .and_then(|version| str::parse::<u32>(version).ok())
            else {
                bail!("No factory type version for link-factory");
            };

            (type_name.to_owned(), version)
        };

        let mut props = Properties::new();
        props.insert(prop::LINK_OUTPUT_NODE, out_node.to_string());
        props.insert(prop::LINK_OUTPUT_PORT, out_port.to_string());
        props.insert(prop::LINK_INPUT_NODE, in_node.to_string());
        props.insert(prop::LINK_INPUT_PORT, in_port.to_string());
        // Links should be torn down when we disconnect; we rebuild them from the
        // persisted desired set on the next startup.
        props.insert(prop::OBJECT_LINGER, "false");

        let new_id = LocalId::new(self.ids.alloc().context("ran out of identifiers")?);

        self.c
            .core_create_object("link-factory", &type_name, version, new_id, &props)?;

        let object = GraphLinkObjectId::new(self.next_link_object);
        self.next_link_object = self.next_link_object.wrapping_add(1);

        self.local_id_to_kind
            .insert(new_id, Kind::GraphLink(object));
        self.created_links.insert(
            object,
            CreatedLink {
                local_id: new_id,
                global_id: None,
                state: None,
            },
        );

        tracing::debug!(
            ?object,
            ?out_node,
            ?out_port,
            ?in_node,
            ?in_port,
            "Creating graph link"
        );
        Ok(object)
    }

    /// Take a client node previously made with [`Stream::create_object`] back
    /// out of the graph.
    pub fn destroy_node(&mut self, node_id: ClientNodeId) -> Result<()> {
        let Some(mut node) = self.client_nodes.remove(node_id) else {
            tracing::warn!(?node_id, "Tried to destroy unknown client node");
            return Ok(());
        };

        // Moved into the queue rather than left to be dropped with the node:
        // what is queued is the descriptor itself, so it stays open until the
        // poll set has been told to let it go. See `Stream::remove_interest`.
        for fd in [node.read_fd.take(), node.write_fd.take()]
            .into_iter()
            .flatten()
        {
            self.remove_interest.push_back(fd);
        }

        self.read_to_client.remove(&node.read_token);
        self.write_to_client.remove(&node.write_token);
        self.tokens.unset(node.read_token.get() as u32);
        self.tokens.unset(node.write_token.get() as u32);

        // A wakeup that arrived just before the destruction is spent, not an error:
        // the set is keyed on the slab index, which is handed back out to the next
        // node made, so a bit left standing names a node that has gone or claims a
        // cycle for one that never asked.
        self.process_set.unset(node_id.into_u32());

        // Everything the node had mapped goes back to the pool with it. These
        // are shared regions the daemon hands out per node — the activation
        // record, the record of every peer it was to signal, the IO areas and
        // each port's buffers — and nothing else can reach them once the node is
        // out of the slab.
        self.memory.free_iter(node.take_activation());
        self.memory.free_iter(node.take_io_position());
        self.memory.free_iter(node.io_clock.take());
        self.memory.free_iter(node.io_control.take());

        for a in node.peer_activations.drain(..) {
            self.memory.free(a.region);
        }

        for port in node.ports.iter_mut() {
            port.free_with(&mut self.memory);
        }

        // Its own ports' globals go with it: they are keyed on the node, and
        // nothing can ask for one of them again.
        self.own_port_globals.retain(|&(n, _, _), _| n != node_id);

        self.local_id_to_kind.remove(&node.id);
        self.c.core_destroy(node.id)?;

        tracing::debug!(?node_id, "Destroyed client node");
        Ok(())
    }

    /// Destroy a link previously created with [`Stream::create_graph_link`].
    pub fn destroy_graph_link(&mut self, object: GraphLinkObjectId) -> Result<()> {
        let Some(link) = self.created_links.remove(&object) else {
            tracing::warn!(?object, "Tried to destroy unknown graph link");
            return Ok(());
        };

        if let Some(global_id) = link.global_id {
            self.link_globals.remove(&global_id);
        }

        self.local_id_to_kind.remove(&link.local_id);
        self.c.core_destroy(link.local_id)?;
        tracing::debug!(?object, "Destroyed graph link");
        Ok(())
    }

    /// Ask the daemon to take down a link this client did not create, naming it
    /// by the global id the registry announced it with.
    pub fn destroy_graph_connection(&mut self, id: GlobalId) -> Result<()> {
        let Some(registry) = self.registry else {
            bail!("No registry to destroy a link through");
        };

        self.c.registry_destroy(registry, id)?;
        tracing::debug!(?id, "Asked for a foreign link to be destroyed");
        Ok(())
    }

    fn node_read_interest(&mut self, node_id: ClientNodeId) -> Result<()> {
        let node = self.client_nodes.get(node_id)?;

        if let Some(read_fd) = &node.read_fd {
            self.read_to_client.insert(node.read_token, node_id);
            self.add_interest.push_back((
                read_fd.as_raw_fd(),
                node.read_token,
                Interest::READ | Interest::HUP | Interest::ERROR,
            ));
        }

        if let Some(write_fd) = &node.write_fd {
            self.write_to_client.insert(node.write_token, node_id);
            self.add_interest.push_back((
                write_fd.as_raw_fd(),
                node.write_token,
                Interest::HUP | Interest::ERROR,
            ));
        }

        Ok(())
    }

    fn core(&mut self, st: Struct<Slice<'_>>) -> Result<()> {
        let op = CoreEvent::from_raw(self.header.op());
        tracing::trace!("Event: {op}");

        match op {
            CoreEvent::INFO => {
                self.core_info_event(st).context(op)?;
            }
            CoreEvent::DONE => {
                self.core_done_event(st).context(op)?;
            }
            CoreEvent::PING => {
                self.core_ping_event(st).context(op)?;
            }
            CoreEvent::ERROR => {
                self.core_error_event(st).context(op)?;
            }
            CoreEvent::BOUND_ID => {
                self.core_bound_id_event(st).context(op)?;
            }
            CoreEvent::ADD_MEM => {
                self.core_add_mem_event(st).context(op)?;
            }
            CoreEvent::DESTROY => {
                self.core_destroy(st).context(op)?;
            }
            CoreEvent::REMOVE_ID_EVENT => {
                self.core_remove_id_event(st).context(op)?;
            }
            op => {
                tracing::warn!("Unsupported event: {op}");
            }
        }

        Ok(())
    }

    fn client(&mut self, st: Struct<Slice<'_>>) -> Result<()> {
        let op = ClientEvent::from_raw(self.header.op());

        match op {
            ClientEvent::INFO => {
                self.client_info(st).context(op)?;
            }
            ClientEvent::ERROR => {
                self.client_error(st).context(op)?;
            }
            op => {
                tracing::warn!("Unsupported event: {op}");
            }
        }

        Ok(())
    }

    fn dynamic(&mut self, st: Struct<Slice<'_>>) -> Result<()> {
        let id = LocalId::new(self.header.id());

        let Some(kind) = self.local_id_to_kind.get(&id) else {
            tracing::warn!(?self.header, "Unknown receiver");
            return Ok(());
        };

        match *kind {
            Kind::Registry => {
                let op = RegistryEvent::from_raw(self.header.op());
                tracing::trace!("Event: {op}");

                match op {
                    RegistryEvent::GLOBAL => {
                        self.registry_global(st).context(op)?;
                    }
                    RegistryEvent::GLOBAL_REMOVE => {
                        self.registry_global_remove(st).context(op)?;
                    }
                    op => {
                        tracing::warn!(?op, "Registry unsupported op");
                    }
                }
            }
            Kind::ClientNode(node_id) => {
                let op = ClientNodeEvent::from_raw(self.header.op());
                tracing::trace!("Event: {op}");

                match op {
                    ClientNodeEvent::TRANSPORT => {
                        self.client_node_transport(node_id, st).context(op)?;
                    }
                    ClientNodeEvent::SET_PARAM => {
                        self.client_node_set_param(node_id, st).context(op)?;
                    }
                    ClientNodeEvent::SET_IO => {
                        self.client_node_set_io(node_id, st).context(op)?;
                    }
                    ClientNodeEvent::COMMAND => {
                        self.client_node_command(node_id, st).context(op)?;
                    }
                    ClientNodeEvent::PORT_SET_PARAM => {
                        self.client_node_port_set_param(node_id, st).context(op)?;
                    }
                    ClientNodeEvent::USE_BUFFERS => {
                        self.client_node_use_buffers(node_id, st).context(op)?;
                    }
                    ClientNodeEvent::PORT_SET_IO => {
                        self.client_node_port_set_io(node_id, st).context(op)?;
                    }
                    ClientNodeEvent::SET_ACTIVATION => {
                        self.client_node_set_activation(node_id, st).context(op)?;
                    }
                    ClientNodeEvent::PORT_SET_MIX_INFO => {
                        self.client_node_set_mix_info(node_id, st).context(op)?;
                    }
                    op => {
                        tracing::warn!("Unsupported event: {op}");
                    }
                }
            }
            Kind::Metadata => {
                let op = MetadataEvent::from_raw(self.header.op());
                tracing::trace!("Event: {op}");

                match op {
                    MetadataEvent::PROPERTY => {
                        self.metadata_property(st).context(op)?;
                    }
                    op => {
                        tracing::warn!(?op, "Metadata unsupported op");
                    }
                }
            }
            Kind::DefaultMetadata => {
                let op = MetadataEvent::from_raw(self.header.op());
                tracing::trace!("Event: {op}");

                match op {
                    MetadataEvent::PROPERTY => {
                        self.default_metadata_property(st).context(op)?;
                    }
                    op => {
                        tracing::warn!(?op, "Metadata unsupported op");
                    }
                }
            }
            Kind::NodeInfo(node) => {
                if NodeEvent::from_raw(self.header.op()) == NodeEvent::INFO {
                    self.node_info_event(node, st).context(NodeEvent::INFO)?;
                }
            }
            Kind::LatencyPort(port) => {
                if op::PortEvent::from_raw(self.header.op()) == op::PortEvent::PARAM {
                    let mut st = st;
                    let (_seq, param, _index, _next) = st.read::<(i32, id::Param, u32, u32)>()?;
                    if param == id::Param::LATENCY {
                        let value = st.read::<Option<Object<Slice<'_>>>>()?;
                        let latency = value
                            .map(|value| value.read::<protocol::param::Latency>())
                            .transpose()?;
                        if let Some(p) = self.graph_ports.get_mut(&port) {
                            // Output latency on an input port is the other
                            // direction and must not replace playback latency.
                            if latency
                                .as_ref()
                                .is_none_or(|latency| latency.direction.0 == 0)
                                && p.latency != latency
                            {
                                p.latency = latency;
                                self.ops.push_back(Op::GraphPortLatencyChanged { id: port });
                            }
                        }
                    }
                }
            }
            Kind::GraphLink(object) => {
                if self.header.op() == LINK_EVENT_INFO {
                    self.link_info_event(object, st).context("Link::Info")?;
                } else {
                    tracing::trace!(?object, ?self.header, "Unexpected event addressed to a graph link");
                }
            }
            Kind::ConnectionInfo(link) => {
                if self.header.op() == LINK_EVENT_INFO {
                    self.connection_info_event(link, st).context("Link::Info")?;
                }
            }
        }

        Ok(())
    }

    #[tracing::instrument(skip_all)]
    fn core_info_event(&mut self, mut st: Struct<Slice<'_>>) -> Result<()> {
        let (id, cookie) = st.read::<(u32, i32)>()?;
        let (user_name, host_name, version, name) =
            st.read::<(String, String, String, String)>()?;
        let change_mask = st.read::<flags::CoreInfoChangeFlags>()?;

        let mut props = st.read::<Struct<_>>()?;

        if change_mask & flags::CoreInfoChangeFlags::PROPS {
            let n_items = props.read::<u32>()?;

            for _ in 0..n_items {
                let (key, value) = props.read::<(String, String)>()?;
                self.core.props.insert(key, value);
            }
        }

        self.core.id = id;
        self.core.cookie = cookie;
        self.core.user_name = user_name;
        self.core.host_name = host_name;
        self.core.version = version;
        self.core.name = name;
        self.ops.push_back(Op::GetRegistry);
        Ok(())
    }

    #[tracing::instrument(skip_all)]
    fn core_done_event(&mut self, mut st: Struct<Slice<'_>>) -> Result<()> {
        let (id, seq) = st.read::<(i32, i32)>()?;

        match id {
            GET_REGISTRY_SYNC => {
                self.ops.push_back(Op::CoreStarted);
                tracing::trace!(id, seq, "Intitial registry sync done");
            }
            CREATE_CLIENT_NODE => {
                tracing::trace!(id, seq, "Client node created");
            }
            // Sent when connected for some reason.
            -1 => {
                tracing::trace!(seq, "Initial core done done event");
            }
            _ => {
                tracing::warn!(id, seq, "Unknown core done event id");
            }
        }

        Ok(())
    }

    #[tracing::instrument(skip_all)]
    fn core_ping_event(&mut self, mut st: Struct<Slice<'_>>) -> Result<()> {
        let id = st.field()?.read_sized()?;
        let seq = st.field()?.read_sized()?;

        tracing::debug!("Core ping {id} with seq {seq}");
        self.ops.push_back(Op::Pong { id, seq });
        Ok(())
    }

    #[tracing::instrument(skip_all)]
    /// An error names the proxy it is about, and one of them is a link. A refused
    /// link is otherwise indistinguishable from one on its way: the handle sits in
    /// `created_links` waiting for a `BoundId` that never comes, and every later
    /// pass sees a link it believes it already made.
    fn core_error_event(&mut self, mut st: Struct<Slice<'_>>) -> Result<()> {
        let id = st.field()?.read_sized::<i32>()?;
        let seq = st.field()?.read_sized::<i32>()?;
        let res = st.field()?.read_sized::<i32>()?;
        let error = st.field()?.read_unsized::<str>()?.to_owned();

        tracing::error!(id, seq, res, error);

        let Ok(local_id) = u32::try_from(id).map(LocalId::new) else {
            return Ok(());
        };

        let Some(Kind::GraphLink(object)) = self.local_id_to_kind.get(&local_id).copied() else {
            return Ok(());
        };

        self.local_id_to_kind.remove(&local_id);

        if let Some(link) = self.created_links.remove(&object)
            && let Some(global_id) = link.global_id
        {
            self.link_globals.remove(&global_id);
        }

        self.ops.push_back(Op::GraphLinkFailed { object, error });
        Ok(())
    }

    #[tracing::instrument(skip_all)]
    fn core_bound_id_event(&mut self, mut st: Struct<Slice<'_>>) -> Result<()> {
        let (local_id, global_id) = st.read::<(LocalId, GlobalId)>()?;
        self.globals.insert(local_id, global_id);
        tracing::debug!(?local_id, ?global_id);

        // If a link we created just got bound, record its global id and surface it.
        let object = match self.local_id_to_kind.get(&local_id) {
            Some(Kind::GraphLink(object)) => Some(*object),
            _ => None,
        };

        if let Some(object) = object {
            if let Some(link) = self.created_links.get_mut(&object) {
                link.global_id = Some(global_id);
            }

            self.link_globals.insert(global_id, object);
            self.ops.push_back(Op::GraphLinkCreated {
                object,
                id: global_id,
            });
        }

        Ok(())
    }

    #[tracing::instrument(skip_all)]
    fn core_add_mem_event(&mut self, mut st: Struct<Slice<'_>>) -> Result<()> {
        let (id, ty, fd, flags) = st.read::<(u32, id::DataType, Fd, flags::MemBlock)>()?;

        let fd = self.take_fd(fd)?;

        let Some(fd) = fd else {
            self.memory.remove(id);
            return Ok(());
        };

        self.memory.insert(id, ty, fd, flags)?;
        Ok(())
    }

    #[tracing::instrument(skip_all)]
    fn core_remove_id_event(&mut self, mut st: Struct<Slice<'_>>) -> Result<()> {
        let id = st.field()?.read_sized::<u32>()?;
        self.forget_removed_id(LocalId::new(id));
        Ok(())
    }

    /// The daemon has released `local_id`: either acknowledging a destroy this
    /// client sent, or because it tore the object down by itself, as it does to
    /// links and bound proxies when a device fails. Either way the id is dead on
    /// the server, so nothing may be sent to it again, and it may be reused.
    fn forget_removed_id(&mut self, local_id: LocalId) {
        match self.local_id_to_kind.get(&local_id).copied() {
            None => {}
            Some(Kind::GraphLink(object)) => {
                self.local_id_to_kind.remove(&local_id);

                if let Some(link) = self.created_links.remove(&object) {
                    if let Some(global_id) = link.global_id {
                        self.link_globals.remove(&global_id);
                    }

                    tracing::debug!(?object, "The daemon removed a link of ours");
                    self.ops.push_back(Op::GraphLinkRemoved { object });
                }
            }
            Some(Kind::NodeInfo(node)) => {
                self.local_id_to_kind.remove(&local_id);
                self.node_info.remove(&node);
                self.node_states.remove(&node);
            }
            Some(Kind::LatencyPort(_)) => {
                self.local_id_to_kind.remove(&local_id);
            }
            Some(Kind::ConnectionInfo(link)) => {
                self.local_id_to_kind.remove(&local_id);
                self.connection_states.remove(&link);
            }
            Some(kind) => {
                tracing::warn!(
                    ?local_id,
                    ?kind,
                    "The daemon removed an object this client still uses"
                );
                return;
            }
        }

        self.globals.remove_by_local(local_id);
        self.ids.unset(local_id.into_u32());
    }

    #[tracing::instrument(skip_all)]
    fn core_destroy(&mut self, mut st: Struct<Slice<'_>>) -> Result<()> {
        let id = st.field()?.read_sized::<u32>()?;

        tracing::debug!(id);
        Ok(())
    }

    #[tracing::instrument(skip_all)]
    fn client_info(&mut self, mut st: Struct<Slice<'_>>) -> Result<()> {
        let id = st.field()?.read::<GlobalId>()?;
        let change_mask = st.field()?.read_sized::<u64>()?;

        let mut props = st.field()?.read_struct()?;

        if change_mask & 0x1 != 0 {
            let n_items = props.field()?.read_sized::<i32>()?;

            for _ in 0..n_items {
                let (key, value) = props.read::<(&str, &str)>()?;
                self.client.props.insert(key, value);
            }
        }

        self.client.id = id;
        Ok(())
    }

    #[tracing::instrument(skip_all)]
    fn client_error(&mut self, mut st: Struct<Slice<'_>>) -> Result<()> {
        let id = st.field()?.read_sized::<i32>()?;
        let res = st.field()?.read_sized::<i32>()?;
        let error = st.field()?.read_unsized::<str>()?.to_owned();
        tracing::error!(id, res, error, "Client errored");
        Ok(())
    }

    #[tracing::instrument(skip_all)]
    fn registry_global(&mut self, mut st: Struct<Slice<'_>>) -> Result<()> {
        let (id, _permissions, ty, _version, mut props) =
            st.read::<(GlobalId, i32, String, u32, Struct<_>)>()?;

        let n_items = props.read::<u32>()?;

        let index = self.registries.vacant_key();

        let mut registry = RegistryEntry {
            ty,
            props: Properties::new(),
        };

        for _ in 0..n_items {
            let (key, value) = props.read::<(&str, &str)>()?;
            registry.props.insert(key, value);
        }

        match registry.ty.as_str() {
            consts::INTERFACE_METADATA => {
                // Only the daemon's own settings object is of interest; the rest
                // annotate specific globals. Binding it replays every key it
                // already holds, so the settings are known without asking.
                match registry.props.get(prop::METADATA_NAME) {
                    Some(consts::METADATA_SETTINGS) => {
                        self.ops.push_back(Op::BindSettings { id });
                    }
                    Some(consts::METADATA_DEFAULT) => {
                        self.ops.push_back(Op::BindDefault { id });
                    }
                    _ => {}
                }
            }
            consts::INTERFACE_FACTORY => {
                if let Some(name) = registry.props.get("factory.name") {
                    self.factories.insert(name.to_owned(), index);
                }
            }
            consts::INTERFACE_NODE => {
                if let Some(name) = registry.props.get(prop::NODE_NAME) {
                    self.node_by_name.insert(name.to_owned(), id);
                }

                self.graph_nodes.insert(
                    id,
                    GraphNode {
                        id,
                        props: registry.props.clone(),
                    },
                );

                self.ops.push_back(Op::GraphNodeAdded { id });
            }
            consts::INTERFACE_PORT => {
                if let Some(node_id) = registry.props.get(prop::NODE_ID)
                    && let Some(port_id) = registry.props.get(prop::PORT_ID)
                    && let Some(direction) = registry.props.get(prop::PORT_DIRECTION)
                    && let Ok(node_id) = str::parse::<GlobalId>(node_id)
                    && let Ok(port_id) = str::parse::<PortId>(port_id)
                    && let Ok(direction) = str::parse::<crate::Direction>(direction)
                {
                    self.graph_ports.insert(
                        id,
                        GraphPort {
                            latency: None,
                            id,
                            node: node_id,
                            port_index: port_id,
                            direction,
                            props: registry.props.clone(),
                        },
                    );

                    // If the owning node is one of our own client-nodes, remember
                    // the global id of this port so we can create graph links to it.
                    if let Some(Kind::ClientNode(client_node_id)) = self
                        .globals
                        .by_global(node_id)
                        .and_then(|local_id| self.local_id_to_kind.get(&local_id))
                    {
                        self.own_port_globals
                            .insert((*client_node_id, direction, port_id), id);
                    }

                    self.ops.push_back(Op::GraphPortAdded { id });
                }
            }
            // Every link in the graph, not only the ones this client asked for:
            // what the graph is *wired* like is a question only these answer,
            // and a link this client created is the one case it already knew
            // about. One that does not name both of its ends is skipped, since
            // there is nothing an owner could do with it.
            consts::INTERFACE_LINK => {
                if let Some(link) = GraphConnection::from_props(id, &registry.props) {
                    self.graph_connections.insert(id, link);
                    self.ops.push_back(Op::GraphConnectionAdded { id });
                }
            }
            _ => {}
        }

        self.id_to_registry.insert(id, index);

        if let Some(kind) = self
            .globals
            .by_global(id)
            .and_then(|local_id| self.local_id_to_kind.get(&local_id))
        {
            match *kind {
                Kind::Registry => {}
                Kind::ClientNode(node_id) => {
                    if self
                        .client_nodes
                        .get_mut(node_id)?
                        .props
                        .extend(&registry.props)
                    {
                        self.ops.push_back(Op::NodeUpdate {
                            node_id,
                            what: NodeUpdateWhat::Properties,
                        });
                    }
                }
                Kind::GraphLink(_)
                | Kind::Metadata
                | Kind::DefaultMetadata
                | Kind::NodeInfo(_)
                | Kind::LatencyPort(_)
                | Kind::ConnectionInfo(_) => {}
            }
        }

        self.registries.insert(registry);
        Ok(())
    }

    /// One property of the settings metadata object, from anyone who changed it.
    #[tracing::instrument(skip_all)]
    fn metadata_property(&mut self, mut st: Struct<Slice<'_>>) -> Result<()> {
        let subject = st.read::<u32>()?;
        let key = st.read::<Option<String>>()?;
        // The declared type of the value. Everything read here is a number
        // written as text, and the daemon leaves the type unset for those.
        let _ = st.read::<Option<String>>()?;
        let value = st.read::<Option<String>>()?;

        if subject != settings::GRAPH {
            return Ok(());
        }

        let changed = match &key {
            Some(key) => self.settings.set(key, value.as_deref()),
            // No key at all means every property of this subject was dropped.
            None => {
                let had = self.settings != GraphSettings::default();
                self.settings = GraphSettings::default();
                had
            }
        };

        tracing::trace!(?key, ?value, changed, "Graph setting");

        if changed {
            self.note_graph_settings_changed();
        }

        Ok(())
    }

    /// Queue a settings-changed event unless one is already waiting.
    fn note_graph_settings_changed(&mut self) {
        if matches!(self.ops.back(), Some(Op::GraphSettingsChanged)) {
            return;
        }

        self.ops.push_back(Op::GraphSettingsChanged);
    }

    /// One property of the default metadata object. Only where a stream has
    /// been moved to is kept.
    #[tracing::instrument(skip_all)]
    fn default_metadata_property(&mut self, mut st: Struct<Slice<'_>>) -> Result<()> {
        let subject = st.read::<u32>()?;
        let key = st.read::<Option<String>>()?;
        let _ = st.read::<Option<String>>()?;
        let value = st.read::<Option<String>>()?;

        let changed = match key.as_deref() {
            None if subject == u32::MAX => {
                let had = !self.metadata_targets.is_empty();
                self.metadata_targets.clear();
                had
            }
            None => self
                .metadata_targets
                .remove(&GlobalId::new(subject))
                .is_some(),
            Some(key @ ("target.object" | "target.node")) => {
                let target = self
                    .metadata_targets
                    .entry(GlobalId::new(subject))
                    .or_default();

                let slot = if key == "target.object" {
                    &mut target.object
                } else {
                    &mut target.node
                };

                let changed = *slot != value;
                *slot = value;

                if target.object.is_none() && target.node.is_none() {
                    self.metadata_targets.remove(&GlobalId::new(subject));
                }

                changed
            }
            Some(_) => false,
        };

        if changed {
            self.note_graph_targets_changed();
        }

        Ok(())
    }

    /// The full properties of a node bound through [`Stream::watch_node_props`].
    #[tracing::instrument(skip_all)]
    fn node_info_event(&mut self, node: GlobalId, mut st: Struct<Slice<'_>>) -> Result<()> {
        let (_id, _max_input, _max_output, change_mask) = st.read::<(u32, u32, u32, u64)>()?;
        let _n_input = st.field()?;
        let _n_output = st.field()?;
        let state = st.field()?.read_sized::<pod::Id<u32>>()?;
        let _error = st.field()?;

        if change_mask & NODE_CHANGE_MASK_STATE != 0 {
            let state = NodeState::from_raw(state.0);

            if self.node_states.insert(node, state) != Some(state) {
                self.ops.push_back(Op::GraphNodeState { id: node, state });
            }
        }

        if change_mask & NODE_CHANGE_MASK_PROPS == 0 {
            return Ok(());
        }

        let mut dict = st.read::<Struct<_>>()?;
        let n_items = dict.read::<u32>()?;
        let mut props = Properties::new();

        for _ in 0..n_items {
            let (key, value) = dict.read::<(&str, &str)>()?;
            props.insert(key, value);
        }

        let same = self
            .node_info
            .get(&node)
            .is_some_and(|old| old.iter().eq(props.iter()));

        if !same {
            self.node_info.insert(node, props);
            self.note_graph_targets_changed();
        }

        Ok(())
    }

    /// What the daemon says of a link this client created: where it stands.
    #[tracing::instrument(skip_all)]
    fn link_info_event(
        &mut self,
        object: GraphLinkObjectId,
        mut st: Struct<Slice<'_>>,
    ) -> Result<()> {
        let Some((state, error)) = read_link_state(&mut st)? else {
            return Ok(());
        };

        let Some(link) = self.created_links.get_mut(&object) else {
            return Ok(());
        };

        if link.state == Some(state) {
            return Ok(());
        }

        link.state = Some(state);
        tracing::debug!(?object, ?state, ?error, "Graph link state");
        self.ops.push_back(Op::GraphLinkState {
            object,
            state,
            error,
        });
        Ok(())
    }

    /// What the daemon says of a link somebody else made, watched with
    /// [`Stream::watch_connection_state`].
    fn connection_info_event(&mut self, link: GlobalId, mut st: Struct<Slice<'_>>) -> Result<()> {
        let Some((state, error)) = read_link_state(&mut st)? else {
            return Ok(());
        };

        if self.connection_states.insert(link, state) == Some(state) {
            return Ok(());
        }

        tracing::debug!(?link, ?state, ?error, "Foreign link state");
        self.ops
            .push_back(Op::GraphConnectionState { id: link, state });
        Ok(())
    }

    /// Where a node watched with [`Stream::watch_node_props`] stands, once
    /// its first info has arrived.
    pub fn node_state(&self, node: GlobalId) -> Option<NodeState> {
        self.node_states.get(&node).copied()
    }

    /// Queue a targets-changed event unless one is already waiting.
    fn note_graph_targets_changed(&mut self) {
        if matches!(self.ops.back(), Some(Op::GraphTargetsChanged)) {
            return;
        }

        self.ops.push_back(Op::GraphTargetsChanged);
    }

    #[tracing::instrument(skip_all)]
    fn registry_global_remove(&mut self, mut st: Struct<Slice<'_>>) -> Result<()> {
        let id = st.read::<GlobalId>()?;
        self.forget_global(id)
    }

    /// Drop a global the registry says is gone, and everything bound to it.
    fn forget_global(&mut self, id: GlobalId) -> Result<()> {
        let Some(registry_index) = self.id_to_registry.remove(&id) else {
            tracing::warn!(?id, "Tried to remove unknown registry");
            return Ok(());
        };

        let Some(registry) = self.registries.try_remove(registry_index) else {
            tracing::warn!(registry_index, "Tried to remove unknown registry index");
            return Ok(());
        };

        tracing::debug!(?registry, "Removed registry");

        // The daemon destroys whatever was bound to the global and releases each
        // id with remove_id after this; the id is freed there and not here, so
        // it cannot be handed out again while that remove_id is still on its way.
        if let Some(local_id) = self.globals.remove_by_global(id) {
            if let Some(kind) = self.local_id_to_kind.remove(&local_id) {
                match kind {
                    Kind::Registry => {}
                    Kind::ClientNode(node_id) => {
                        if self.client_nodes.remove(node_id).is_none() {
                            tracing::warn!(?node_id, "Tried to remove unknown client node");
                        } else {
                            tracing::info!(?node_id, "Removed client node");
                        }
                    }
                    Kind::Metadata => {
                        // The settings went away with the daemon they belong to.
                        // Forgetting them rather than keeping the last values
                        // means nothing reports a quantum as enforced when there
                        // is no longer anything enforcing it.
                        self.settings_metadata = None;
                        self.settings = GraphSettings::default();
                        self.note_graph_settings_changed();
                    }
                    Kind::DefaultMetadata => {
                        self.default_metadata = None;

                        if !self.metadata_targets.is_empty() {
                            self.metadata_targets.clear();
                            self.note_graph_targets_changed();
                        }
                    }
                    Kind::GraphLink(_) => {}
                    Kind::NodeInfo(node) => {
                        self.node_info.remove(&node);
                        self.node_states.remove(&node);
                    }
                    Kind::LatencyPort(_) => {}
                    Kind::ConnectionInfo(link) => {
                        self.connection_states.remove(&link);
                    }
                }
            }
        }

        // Drop the removed global from the observed graph model.
        if let Some(node) = self.graph_nodes.remove(&id) {
            if let Some(name) = node.name()
                && self.node_by_name.get(name) == Some(&id)
            {
                self.node_by_name.remove(name);
            }

            self.ops.push_back(Op::GraphNodeRemoved { id });
        }

        if let Some(port) = self.graph_ports.remove(&id) {
            if let Some(Kind::ClientNode(client_node_id)) = self
                .globals
                .by_global(port.node)
                .and_then(|local_id| self.local_id_to_kind.get(&local_id))
            {
                self.own_port_globals
                    .remove(&(*client_node_id, port.direction, port.port_index));
            }

            self.ops.push_back(Op::GraphPortRemoved { id });
        }

        if self.graph_connections.remove(&id).is_some() {
            self.ops.push_back(Op::GraphConnectionRemoved { id });
        }

        // If a link we created was removed (e.g. an endpoint disappeared and the
        // server tore the link down), surface it so the owner can recreate it.
        if let Some(object) = self.link_globals.remove(&id) {
            self.created_links.remove(&object);
            self.ops.push_back(Op::GraphLinkRemoved { object });
        }

        Ok(())
    }

    #[tracing::instrument(skip(self, st))]
    fn client_node_transport(
        &mut self,
        node_id: ClientNodeId,
        mut st: Struct<Slice<'_>>,
    ) -> Result<()> {
        let read_fd = st.field()?.read::<Fd>()?;
        let write_fd = st.field()?.read::<Fd>()?;
        let mem_id = st.field()?.read::<i32>()?;
        let offset = st.field()?.read::<usize>()?;
        let size = st.field()?.read::<usize>()?;

        let read_fd = self.take_fd(read_fd)?;
        let write_fd = self.take_fd(write_fd)?;

        let node = self.client_nodes.get_mut(node_id)?;

        if let Some(a) = node.take_activation() {
            self.memory.free(a);
        }

        let Ok(mem_id) = u32::try_from(mem_id) else {
            return Ok(());
        };

        let region = self
            .memory
            .map(mem_id, offset, size)?
            .cast::<ffi::NodeActivation>()?;

        if let Some(a) = node.replace_activation(region) {
            self.memory.free(a);
        }

        tracing::debug!(?node_id, ?read_fd, ?write_fd, mem_id, offset, size);

        node.read_fd = read_fd.map(EventFd::from);
        node.write_fd = write_fd.map(EventFd::from);

        if node.read_fd.is_some() {
            self.ops.push_back(Op::NodeReadInterest { node_id });
        }

        Ok(())
    }

    #[tracing::instrument(skip(self, st))]
    fn client_node_set_param(
        &mut self,
        node_id: ClientNodeId,
        mut st: Struct<Slice<'_>>,
    ) -> Result<()> {
        let node = self.client_nodes.get_mut(node_id)?;

        let id = st.field()?.read_sized::<id::Param>()?;
        let _flags = st.field()?.read_sized::<i32>()?;

        let what = if let Some(obj) = st.field()?.read_option()? {
            tracing::trace!(?id, "set");
            // Accepted rather than set: this is the server's own word, so there
            // is nothing to announce back and nothing to mark modified. See
            // `Parameters::accept`, and `Bridge::apply_device_props` for what a
            // client does with one — which is to answer with what it *did*.
            node.params.accept(id, [obj.read_object()?.to_owned()?])?;
            NodeUpdateWhat::SetNodeParam(id)
        } else {
            tracing::trace!(?id, "remove");
            node.params.remove(id);
            NodeUpdateWhat::RemoveNodeParam(id)
        };

        self.ops.push_back(Op::NodeUpdate { node_id, what });
        Ok(())
    }

    #[tracing::instrument(skip(self, st))]
    fn client_node_set_io(
        &mut self,
        node_id: ClientNodeId,
        mut st: Struct<Slice<'_>>,
    ) -> Result<()> {
        let node = self.client_nodes.get_mut(node_id)?;

        let id = st.field()?.read_sized::<id::IoType>()?;
        let mem_id = st.field()?.read_sized::<i32>()?;
        let offset = st.field()?.read_sized::<usize>()?;
        let size = st.field()?.read_sized::<usize>()?;

        match id {
            id::IoType::CONTROL => {
                let Ok(mem_id) = u32::try_from(mem_id) else {
                    if let Some(region) = node.io_control.take() {
                        self.memory.free(region);
                    }

                    return Ok(());
                };

                let region = self.memory.map(mem_id, offset, size)?;

                if let Some(region) = node.io_control.replace(region) {
                    self.memory.free(region);
                }
            }
            id::IoType::CLOCK => {
                let Ok(mem_id) = u32::try_from(mem_id) else {
                    if let Some(region) = node.io_clock.take() {
                        self.memory.free(region);
                    }

                    return Ok(());
                };

                let region = self.memory.map(mem_id, offset, size)?.cast()?;

                if let Some(region) = node.io_clock.replace(region) {
                    self.memory.free(region);
                }
            }
            id::IoType::POSITION => {
                let Ok(mem_id) = u32::try_from(mem_id) else {
                    if let Some(region) = node.take_io_position() {
                        self.memory.free(region);
                    }

                    return Ok(());
                };

                // Mapped before the old one is let go, so the node is never
                // momentarily without a position: a node whose `active_driver_id`
                // disagrees with the driver's is walked past by `node_ready`, and
                // clearing first left a window where the graph read
                // `SPA_ID_INVALID` and skipped a cycle.
                let region = self
                    .memory
                    .map(mem_id, offset, size)?
                    .cast::<ffi::IoPosition>()?;

                if let Some(region) = node.replace_io_position(region) {
                    self.memory.free(region);
                }
            }
            _ => {
                tracing::warn!(?id, "Unsupported IO type in set IO");
                return Ok(());
            }
        }

        Ok(())
    }

    #[tracing::instrument(skip(self, st))]
    fn client_node_command(
        &mut self,
        node_id: ClientNodeId,
        mut st: Struct<Slice<'_>>,
    ) -> Result<()> {
        let _node = self.client_nodes.get_mut(node_id)?;

        let obj = st.field()?.read_object()?;

        let _object_type = id::CommandType::from_id(obj.object_type());
        let object_id = id::NodeCommand::from_id(obj.object_id());

        tracing::trace!(?object_id);

        match object_id {
            id::NodeCommand::START => {
                self.ops.push_back(Op::NodeStart { node_id });
            }
            id::NodeCommand::PAUSE => {
                self.ops.push_back(Op::NodePause { node_id });
            }
            id::NodeCommand::SUSPEND => {
                self.ops.push_back(Op::NodeSuspend { node_id });
            }
            _ => {
                tracing::warn!(?object_id, "Unsupported command");
            }
        }

        Ok(())
    }

    #[tracing::instrument(skip(self, st))]
    fn client_node_port_set_param(
        &mut self,
        node_id: ClientNodeId,
        mut st: Struct<Slice<'_>>,
    ) -> Result<()> {
        let node = self.client_nodes.get_mut(node_id)?;

        let direction = st.field()?.read::<Direction>()?;
        let port_id = st.field()?.read::<PortId>()?;
        let id = st.field()?.read_sized::<id::Param>()?;
        let flags = st.field()?.read_sized::<u32>()?;

        let port = node.ports.get_mut(from_protocol(direction)?, port_id)?;

        let what = if let Some(value) = st.read::<Option<Object<Slice<'_>>>>()? {
            tracing::trace!(?id, flags, object = ?value, "set");
            port.params.set(id, [PortParam::with_flags(value, flags)])?;
            NodeUpdateWhat::SetPortParam(direction, port_id, id)
        } else {
            tracing::trace!(?id, flags, "remove");
            _ = port.params.remove(id);
            NodeUpdateWhat::RemovePortParam(direction, port_id, id)
        };

        self.ops.push_back(Op::NodeUpdate { node_id, what });
        Ok(())
    }

    #[tracing::instrument(skip(self, st))]
    fn client_node_use_buffers(
        &mut self,
        node_id: ClientNodeId,
        mut st: Struct<Slice<'_>>,
    ) -> Result<()> {
        let node = self.client_nodes.get_mut(node_id)?;

        let (direction, port_id, mix_id, _flags, n_buffers) = st
            .read::<(Direction, PortId, MixId, u32, u32)>()
            .context("reading header")?;

        // Counts off the wire are bounded before anything is allocated from them:
        // this decode runs on the audio thread's poll loop, so a peer announcing
        // four billion buffers is an unbounded allocation there before it is a
        // protocol error. Bounded against what the negotiation fixed — livemix
        // advertises at most `MAX_BUFFERS` buffers of one block each.
        if n_buffers > MAX_BUFFERS {
            bail!("{n_buffers} buffers is past the {MAX_BUFFERS} that were offered");
        }

        let mut buffers = Vec::new();

        for id in 0..n_buffers {
            let (mem_id, offset, size, n_metas) = st
                .read::<(u32, usize, usize, u32)>()
                .with_context(|| anyhow!("reading buffer {id}"))?;

            if n_metas > MAX_METAS {
                bail!("buffer {id} announced {n_metas} metas, past the {MAX_METAS} allowed");
            }

            let mm = self
                .memory
                .map(mem_id, offset, size)
                .context("mapping buffer")?;

            let mut metas = Vec::new();

            let mut region = mm.clone();

            for _ in 0..n_metas {
                let (ty, size) = st.read::<(id::Meta, usize)>()?;
                self.memory.track(&region);

                metas.push(buffer::Meta {
                    ty,
                    region: region.clone(),
                });

                region = region.offset(size, 8)?;
            }

            let mut datas = Vec::new();

            let n_datas = st.read::<usize>()?;

            // **At least one, and not more than were offered.** A buffer with no
            // block is what makes `datas[0]` on the process path a panic rather
            // than a guard; refusing it here is the cheapest place to make that
            // impossible rather than merely handled, and the guards are still
            // there because this decode is not the only way a port can be left
            // without one.
            if n_datas == 0 || n_datas > MAX_DATAS {
                bail!("buffer {id} announced {n_datas} data blocks, and one was asked for");
            }

            for id in 0..n_datas {
                let chunk = region.clone().size(mem::size_of::<ffi::Chunk>())?.cast()?;
                region = region.offset(mem::size_of::<ffi::Chunk>(), 8)?;
                self.memory.track(&chunk);

                let (ty, data, flags, offset, max_size) = st
                    .read::<(id::DataType, u32, flags::DataFlag, usize, usize)>()
                    .with_context(|| anyhow!("reading data for buffer {id}"))?;

                let region = match ty {
                    id::DataType::MEM_PTR => {
                        let Ok(data) = usize::try_from(data) else {
                            bail!("Invalid data offset {data} for data type {ty:?}");
                        };

                        let region = mm.offset(data, 1)?.size(max_size)?;

                        self.memory.track(&region);
                        region
                    }
                    id::DataType::MEM_FD => self.memory.map(data, offset, max_size)?,
                    ty => {
                        bail!("Unsupported data type {ty:?} in use buffers");
                    }
                };

                datas.push(buffer::Data {
                    region,
                    flags,
                    chunk,
                });
            }

            self.memory.free(mm);
            buffers.push(Buffer::new(id, metas, datas));
        }

        tracing::trace!(
            ?direction,
            ?port_id,
            ?mix_id,
            buffers = buffers.len(),
            "UseBuffers"
        );

        let buffers = Buffers { mix_id, buffers };

        node.ports
            .get_mut(from_protocol(direction)?, port_id)?
            .replace_buffers(buffers, |b| {
                for buffer in b.buffers {
                    for meta in buffer.metas {
                        self.memory.free(meta.region);
                    }

                    for data in buffer.datas {
                        self.memory.free(data.region);
                        self.memory.free(data.chunk);
                    }
                }
            });

        Ok(())
    }

    #[tracing::instrument(skip(self, st))]
    fn client_node_port_set_io(
        &mut self,
        node_id: ClientNodeId,
        mut st: Struct<Slice<'_>>,
    ) -> Result<()> {
        let node = self.client_nodes.get_mut(node_id)?;

        let (direction, port_id, mix_id, id, mem_id, offset, size) =
            st.read::<(Direction, PortId, MixId, id::IoType, i32, usize, usize)>()?;

        let port = node.ports.get_mut(from_protocol(direction)?, port_id)?;

        let mem_id = u32::try_from(mem_id).ok();

        tracing::trace!(?direction, ?port_id, ?mix_id, ?id, ?mem_id, "SetIO");

        let span = tracing::info_span!(
            "client_node_port_set_io",
            ?direction,
            ?port_id,
            ?mix_id,
            ?id,
            ?mem_id
        );
        let _span = span.enter();

        match id {
            id::IoType::CLOCK => {
                ensure!(mix_id == MixId::ZERO, "Mix ID must be 0 for CLOCK IO type");

                let Some(mem_id) = mem_id else {
                    if let Some(region) = port.io_clock.take() {
                        self.memory.free(region);
                    };

                    return Ok(());
                };

                let region = self.memory.map(mem_id, offset, size)?.cast()?;

                if let Some(region) = port.io_clock.replace(region) {
                    self.memory.free(region);
                }
            }
            id::IoType::POSITION => {
                ensure!(
                    mix_id == MixId::ZERO,
                    "Mix ID must be 0 for POSITION IO type"
                );

                let Some(mem_id) = mem_id else {
                    if let Some(region) = port.io_position.take() {
                        self.memory.free(region);
                    };

                    return Ok(());
                };

                let region = self.memory.map(mem_id, offset, size)?.cast()?;

                if let Some(region) = port.io_position.replace(region) {
                    self.memory.free(region);
                }
            }
            id::IoType::BUFFERS => {
                port.receivers_changed();
                // Free everything on the specified mix since the I/O area has
                // changed and there are no other recourses for freeing reserved
                // buffers.
                port.buffers.free_all(mix_id);

                // A given mix uses either a sync or an async area, never both, so
                // drop any prior area for this mix before installing a new one.
                for buf in port.mixes.extract_if(.., |b| b.mix_id == mix_id) {
                    buf.free(&mut self.memory);
                }

                if let Some(mem_id) = mem_id {
                    let region = self.memory.map(mem_id, offset, size)?.cast()?;
                    port.mixes.push(PortMixInner {
                        mix_id,
                        direction: port.direction,
                        io: MixIo::Sync(region),
                        delivered: AtomicBool::new(false),
                    });
                }
            }
            id::IoType::ASYNC_BUFFERS => {
                port.receivers_changed();
                port.buffers.free_all(mix_id);

                for buf in port.mixes.extract_if(.., |b| b.mix_id == mix_id) {
                    buf.free(&mut self.memory);
                }

                if let Some(mem_id) = mem_id {
                    let region = self.memory.map(mem_id, offset, size)?.cast()?;
                    port.mixes.push(PortMixInner {
                        mix_id,
                        direction: port.direction,
                        io: MixIo::Async(region),
                        delivered: AtomicBool::new(false),
                    });
                }
            }
            id => {
                tracing::warn!(?id, "Unsupported IO type in port set IO");
                return Ok(());
            }
        }

        Ok(())
    }

    #[tracing::instrument(skip(self, st))]
    fn client_node_set_activation(
        &mut self,
        node_id: ClientNodeId,
        mut st: Struct<Slice<'_>>,
    ) -> Result<()> {
        let peer_id = st.field()?.read_sized::<u32>()?;
        let signal_fd = st.field()?.read_sized::<Fd>()?;
        let mem_id = st.field()?.read_sized::<i32>()?;
        let offset = st.field()?.read_sized::<usize>()?;
        let size = st.field()?.read_sized::<usize>()?;

        let signal_fd = self.take_fd(signal_fd)?;

        let node = self.client_nodes.get_mut(node_id)?;

        for a in node
            .peer_activations
            .extract_if(.., |a| a.peer_id == peer_id)
        {
            self.memory.free(a.region);
        }

        let (Ok(mem_id), Some(signal_fd)) = (u32::try_from(mem_id), signal_fd) else {
            return Ok(());
        };

        let signal_fd = EventFd::from(signal_fd);
        let region = self.memory.map(mem_id, offset, size)?.cast()?;

        let peer = unsafe { PeerActivation::new(peer_id, signal_fd, region) };
        node.peer_activations.push(peer);
        Ok(())
    }

    #[tracing::instrument(skip(self, st))]
    fn client_node_set_mix_info(
        &mut self,
        node_id: ClientNodeId,
        mut st: Struct<Slice<'_>>,
    ) -> Result<()> {
        let direction = st.read::<Direction>()?;
        let port_id = st.read::<PortId>()?;
        let mix_id = st.read::<MixId>()?;
        let peer_id = st.read::<i32>()?;
        let peer_id = u32::try_from(peer_id).ok().map(PortId::new);

        tracing::trace!(?direction, ?port_id, ?mix_id, ?peer_id, "SetMixInfo");

        let mut st = st.read::<Struct<_>>()?;
        let n_items = st.read::<u32>()?;

        let mut props = Properties::new();

        for _ in 0..n_items {
            let (key, value) = st.read::<(String, String)>()?;
            props.insert(key, value);
        }

        let node = self.client_nodes.get_mut(node_id)?;
        let port = node.ports.get_mut(from_protocol(direction)?, port_id)?;

        port.receivers_changed();
        if let Some(peer_id) = peer_id {
            port.mix_info.insert(mix_id, peer_id, props);
        } else {
            port.mix_info.remove(mix_id);
        }

        Ok(())
    }
}

/// A protocol value converted into the one this crate speaks in.
pub(crate) trait FromProtocol {
    type Output;

    fn from_protocol(value: Self) -> Result<Self::Output>;
}

impl FromProtocol for Direction {
    type Output = crate::Direction;

    #[inline]
    fn from_protocol(value: Self) -> Result<crate::Direction> {
        match value {
            Direction::INPUT => Ok(crate::Direction::Input),
            Direction::OUTPUT => Ok(crate::Direction::Output),
            this => bail!("Unsupported port direction: {this:?}"),
        }
    }
}

#[inline]
fn from_protocol<T>(direction: T) -> Result<T::Output>
where
    T: FromProtocol,
{
    T::from_protocol(direction)
}

/// Read a frame from the current buffer.
fn frame<'buf>(buf: &'buf mut RecvBuf, header: &Header) -> Result<Option<Pod<Slice<'buf>>>> {
    let size = header.size() as usize;

    let Some(bytes) = buf.read_bytes(size) else {
        return Ok(None);
    };

    Ok(Some(Pod::new(pod::buf::slice(bytes))))
}

#[derive(Default, Debug)]
struct CoreState {
    id: u32,
    cookie: i32,
    user_name: String,
    host_name: String,
    version: String,
    name: String,
    props: Properties,
}

#[derive(Debug)]
struct ClientState {
    id: GlobalId,
    props: Properties,
}

#[derive(Debug)]
struct RegistryEntry {
    ty: String,
    props: Properties,
}

#[derive(Debug, Clone, Copy)]
enum Kind {
    Registry,
    ClientNode(ClientNodeId),
    GraphLink(GraphLinkObjectId),
    Metadata,
    DefaultMetadata,
    NodeInfo(GlobalId),
    LatencyPort(GlobalId),
    ConnectionInfo(GlobalId),
}

/// Where the default metadata says one stream is to be linked.
#[derive(Debug, Default)]
struct MetadataTarget {
    object: Option<String>,
    node: Option<String>,
}

/// A PipeWire link object created by this client.
#[derive(Debug)]
struct CreatedLink {
    local_id: LocalId,
    global_id: Option<GlobalId>,
    state: Option<LinkState>,
}

#[derive(Debug)]
enum NodeUpdateWhat {
    None,
    Properties,
    SetNodeParam(id::Param),
    RemoveNodeParam(id::Param),
    SetPortParam(Direction, PortId, id::Param),
    RemovePortParam(Direction, PortId, id::Param),
}

#[derive(Debug)]
enum Op {
    CoreHello,
    GetRegistry,
    BindSettings {
        id: GlobalId,
    },
    BindDefault {
        id: GlobalId,
    },
    GraphSettingsChanged,
    GraphTargetsChanged,
    CoreStarted,
    Pong {
        id: u32,
        seq: u32,
    },
    ObjectCreated {
        kind: ObjectKind,
    },
    NodeUpdate {
        node_id: ClientNodeId,
        what: NodeUpdateWhat,
    },
    NodeStart {
        node_id: ClientNodeId,
    },
    NodePause {
        node_id: ClientNodeId,
    },
    NodeSuspend {
        node_id: ClientNodeId,
    },
    NodeReadInterest {
        node_id: ClientNodeId,
    },
    GraphNodeAdded {
        id: GlobalId,
    },
    GraphNodeRemoved {
        id: GlobalId,
    },
    GraphPortAdded {
        id: GlobalId,
    },
    GraphPortRemoved {
        id: GlobalId,
    },
    GraphPortLatencyChanged {
        id: GlobalId,
    },
    GraphConnectionAdded {
        id: GlobalId,
    },
    GraphConnectionRemoved {
        id: GlobalId,
    },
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
    GraphLinkState {
        object: GraphLinkObjectId,
        state: LinkState,
        error: Option<String>,
    },
    GraphNodeState {
        id: GlobalId,
        state: NodeState,
    },
    GraphConnectionState {
        id: GlobalId,
        state: LinkState,
    },
}

#[derive(Debug)]
pub struct GlobalMap {
    global_to_local: BTreeMap<GlobalId, LocalId>,
    local_to_global: BTreeMap<LocalId, GlobalId>,
}

impl GlobalMap {
    #[inline]
    fn new() -> Self {
        Self {
            global_to_local: BTreeMap::new(),
            local_to_global: BTreeMap::new(),
        }
    }

    #[inline]
    fn insert(&mut self, local_id: LocalId, global_id: GlobalId) {
        self.global_to_local.insert(global_id, local_id);
        self.local_to_global.insert(local_id, global_id);
    }

    /// Map a global to a local id.
    #[inline]
    fn by_global(&self, global_id: GlobalId) -> Option<LocalId> {
        self.global_to_local.get(&global_id).copied()
    }

    /// Map a local to a global id.
    #[inline]
    fn by_local(&self, local_id: LocalId) -> Option<GlobalId> {
        self.local_to_global.get(&local_id).copied()
    }

    #[inline]
    fn remove_by_local(&mut self, local_id: LocalId) -> Option<GlobalId> {
        let global_id = self.local_to_global.remove(&local_id);

        if let Some(global_id) = global_id {
            self.global_to_local.remove(&global_id);
        }

        global_id
    }

    #[inline]
    fn remove_by_global(&mut self, global_id: GlobalId) -> Option<LocalId> {
        let local_id = self.global_to_local.remove(&global_id);

        if let Some(local_id) = local_id {
            self.local_to_global.remove(&local_id);
        }

        local_id
    }
}

/// The state a link's info event reports, when this event changes it.
fn read_link_state(st: &mut Struct<Slice<'_>>) -> Result<Option<(LinkState, Option<String>)>> {
    let (_id, _out_node, _out_port, _in_node, _in_port) = st.read::<(u32, u32, u32, u32, u32)>()?;
    let change_mask = st.read::<u64>()?;
    let state = st.read::<i32>()?;
    let error = st.read::<Option<String>>()?;

    if change_mask & LINK_CHANGE_MASK_STATE == 0 {
        return Ok(None);
    }

    Ok(Some((LinkState::from_raw(state), error)))
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use protocol::{Connection, Properties};

    use super::*;

    fn stream() -> (Stream, UnixStream) {
        let (ours, theirs) = UnixStream::pair().expect("a socket pair");
        let stream =
            Stream::new(Connection::from_socket(ours), Properties::new()).expect("a stream");
        (stream, theirs)
    }

    fn bound_link(stream: &mut Stream, global: u32) -> (LocalId, GraphLinkObjectId, GlobalId) {
        let local = LocalId::new(stream.ids.alloc().expect("an identifier"));
        let object = GraphLinkObjectId::new(stream.next_link_object);
        stream.next_link_object += 1;
        let global = GlobalId::new(global);
        stream
            .local_id_to_kind
            .insert(local, Kind::GraphLink(object));
        stream.created_links.insert(
            object,
            CreatedLink {
                local_id: local,
                global_id: Some(global),
                state: None,
            },
        );
        stream.link_globals.insert(global, object);
        stream.globals.insert(local, global);
        (local, object, global)
    }

    #[test]
    fn a_link_the_daemon_removes_is_forgotten_and_reported() {
        let (mut stream, _peer) = stream();
        let (local, object, global) = bound_link(&mut stream, 120);

        stream.forget_removed_id(local);

        assert!(stream.created_links.is_empty());
        assert!(stream.link_globals.is_empty());
        assert_eq!(stream.globals.by_global(global), None);
        assert!(!stream.ids.test(local.into_u32()));
        assert!(
            stream
                .ops
                .iter()
                .any(|op| matches!(op, Op::GraphLinkRemoved { object: o } if *o == object))
        );
    }

    #[test]
    fn a_removed_id_reused_is_not_freed_by_its_old_global() {
        let (mut stream, _peer) = stream();
        let (local, _, old) = bound_link(&mut stream, 120);

        stream.forget_removed_id(local);
        let (reused, _, _) = bound_link(&mut stream, 121);
        assert_eq!(reused, local);

        assert_eq!(stream.globals.remove_by_global(old), None);
        assert!(stream.ids.test(reused.into_u32()));
    }

    /// **An id is not reused before the daemon releases it.** The registry
    /// says a link is gone before the daemon's remove_id for it arrives; a link
    /// made again in between must get an id of its own, or that late
    /// remove_id would take the new link for the old one.
    #[test]
    fn a_link_remade_after_its_global_goes_keeps_its_own_id() {
        let (mut stream, _peer) = stream();
        let (old_local, old_object, global) = bound_link(&mut stream, 120);
        let index = stream.registries.insert(RegistryEntry {
            ty: consts::INTERFACE_LINK.to_owned(),
            props: Properties::new(),
        });
        stream.id_to_registry.insert(global, index);

        stream.forget_global(global).expect("forgotten");
        assert!(
            stream
                .ops
                .iter()
                .any(|op| matches!(op, Op::GraphLinkRemoved { object } if *object == old_object))
        );

        let (new_local, new_object, _) = bound_link(&mut stream, 121);
        assert_ne!(new_local, old_local);

        stream.ops.clear();
        stream.forget_removed_id(old_local);

        assert!(stream.created_links.contains_key(&new_object));
        assert!(stream.ops.is_empty());
        assert!(!stream.ids.test(old_local.into_u32()));
    }

    #[test]
    fn a_destroy_we_sent_is_acknowledged_without_a_report() {
        let (mut stream, _peer) = stream();
        let (local, object, _) = bound_link(&mut stream, 120);

        stream.destroy_graph_link(object).expect("destroyed");
        stream.ops.clear();
        stream.forget_removed_id(local);

        assert!(!stream.ids.test(local.into_u32()));
        assert!(stream.ops.is_empty());
    }
}
