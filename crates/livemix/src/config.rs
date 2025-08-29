use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fs;
use std::io;
use std::mem;
use std::path::Path;

use anyhow::Result;
use api::{BusUuid, Channel, Color, ControlGroupUuid, ControlTarget, Direction, Link, PortUuid};
use musli::json;
use musli::{Decode, Encode};
use rand::Rng;
use tempfile::NamedTempFile;
use uuid::Uuid;

use crate::SharedClient;
use crate::shared::{self, ClientEvent};

const ID_ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
const BASE: [u8; 6] = [0xde, 0xad, 0xbe, 0xef, 0x79, 0x86];

#[derive(Debug)]
pub(crate) struct Config {
    /// Machine id.
    pub(crate) id: String,
    /// Ports.
    pub(crate) ports: Vec<Port>,
    /// Buses.
    pub(crate) buses: BTreeMap<BusUuid, Bus>,
    /// Control groups.
    pub(crate) control_groups: Vec<ControlGroup>,
    /// If the config in-memory has been modified.
    pub(crate) changed: bool,
}

impl Config {
    /// Construct a new default config.
    pub(crate) fn new() -> Self {
        let mut config = Self {
            id: random_id(),
            ports: Vec::new(),
            buses: BTreeMap::new(),
            control_groups: Vec::new(),
            changed: true,
        };

        let main_bus_id = BusUuid::new(Uuid::now_v6(&config.machine_id()));

        config.buses.insert(
            main_bus_id,
            Bus {
                id: main_bus_id,
                name: String::from("main"),
                order: 0,
                gain: 1.0,
                links: BTreeMap::new(),
            },
        );

        config
    }

    /// Load a configuration from default paths.
    pub(crate) fn from_path(path: impl AsRef<Path>) -> Result<Config> {
        const ENCODING: json::Encoding = json::Encoding::new();

        let path = path.as_ref();

        let config = match fs::read_to_string(path) {
            Ok(data) => {
                let mut out = String::with_capacity(data.len());

                for line in data.split('\n') {
                    let line = line.trim();

                    if line.starts_with('#') {
                        continue;
                    }

                    out.push_str(line.trim());
                }

                let cx = musli::context::new().with_trace();

                let result = ENCODING.from_str_with(&cx, &out);

                for error in cx.errors() {
                    tracing::error!("{}: {error}", path.display());
                }

                let file_config: FileConfig = result?;
                let ports = file_config.ports;

                let (id, changed) = match file_config.id {
                    Some(id) => (id, false),
                    None => (random_id(), true),
                };

                let mut buses = BTreeMap::new();

                for bus in file_config.buses {
                    buses.insert(bus.id, Bus::from_config(bus));
                }

                // Control groups.
                let mut control_groups = Vec::new();

                for group in file_config.control_groups {
                    control_groups.push(group);
                }

                Config {
                    id,
                    ports,
                    buses,
                    control_groups,
                    changed,
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Config::new(),
            Err(e) => return Err(anyhow::Error::new(e)),
        };

        Ok(config)
    }

    /// Derive a machine id from the configured id.
    pub(crate) fn machine_id(&self) -> [u8; 6] {
        let mut base = BASE;

        for (n, b) in self.id.as_bytes().iter().enumerate() {
            base[n % base.len()] ^= b;
        }

        base
    }

    /// Save the config to a file.
    pub(crate) fn update_from_shared(&mut self, client: &SharedClient) -> Result<()> {
        let state = client.shared();

        while let Some(ev) = client.next() {
            match ev {
                ClientEvent::PortUpdated(port_uuid) => {
                    let ports = state.shared_ports();

                    let Some(p) = ports.get(port_uuid) else {
                        continue;
                    };

                    if let Some(port) = self.ports.iter_mut().find(|p| p.id == port_uuid) {
                        port.order = p.order;
                        port.channel = p.channel;
                        port.color = p.color;
                        port.name = p.name.clone();
                        port.gain = p.state.gain;
                        port.mute = p.state.mute;
                        port.solo = p.state.solo;
                    } else {
                        self.ports.push(Port {
                            direction: p.direction,
                            id: p.id,
                            channel: p.channel,
                            color: p.color,
                            order: p.order,
                            name: p.name.clone(),
                            gain: p.state.gain,
                            mute: p.state.mute,
                            solo: p.state.solo,
                        });
                    }

                    self.changed = true;
                }
                ClientEvent::PortRemoved(port_uuid) => {
                    self.ports.retain(|p| p.id != port_uuid);
                    self.changed = true;
                }
                ClientEvent::BusUpdated(bus_id) => {
                    let buses = state.shared_buses();

                    let Some(b) = buses.get(&bus_id) else {
                        continue;
                    };

                    if let Some(bus) = self.buses.get_mut(&bus_id) {
                        bus.order = b.order;
                        bus.name = b.name.clone();
                        bus.gain = b.gain;
                    } else {
                        self.buses.insert(bus_id, Bus::from_shared(bus_id, b));
                    }

                    self.changed = true;
                }
                ClientEvent::BusRemoved(bus_id) => {
                    if self.buses.remove(&bus_id).is_some() {
                        self.changed = true;
                    }
                }
                ClientEvent::LinkUpdated(bus_id, link) => {
                    let buses = state.shared_buses();

                    let Some(b) = buses.get(&bus_id) else {
                        continue;
                    };

                    let Some(bl) = b.links.get(&link) else {
                        continue;
                    };

                    let Some(bus) = self.buses.get_mut(&bus_id) else {
                        continue;
                    };

                    match bus.links.entry(link) {
                        Entry::Occupied(mut e) => {
                            let link = e.get_mut();
                            link.enabled = bl.enabled;
                            link.gain = bl.state.gain;
                            link.mute = bl.state.mute;
                            link.solo = bl.state.solo;
                            self.changed = true;
                        }
                        Entry::Vacant(e) => {
                            e.insert(BusLink::from_shared(bl));
                            self.changed = true;
                        }
                    }
                }
                ClientEvent::PortsReordered => {
                    let ports = state.shared_ports();

                    for p in &mut self.ports {
                        if let Some(port) = ports.get(p.id) {
                            p.order = port.order;
                        }
                    }
                }
                ClientEvent::BusesReordered => {
                    let buses = state.shared_buses();

                    for (bus_id, bus) in &mut self.buses {
                        if let Some(b) = buses.get(bus_id) {
                            bus.order = b.order;
                        }
                    }
                }
                ClientEvent::ControlTargetAssigned(group_id, target) => {
                    if let Some(group) = self.control_groups.iter_mut().find(|g| g.id == group_id) {
                        if !group.targets.contains(&target) {
                            group.targets.push(target);
                            self.changed = true;
                        }
                    } else {
                        self.control_groups.push(ControlGroup {
                            id: group_id,
                            targets: vec![target],
                        });

                        self.changed = true;
                    }
                }
                ClientEvent::ControlTargetUnassigned(group_id, target) => {
                    if let Some(group) = self.control_groups.iter_mut().find(|g| g.id == group_id) {
                        if let Some(pos) = group.targets.iter().position(|&t| t == target) {
                            group.targets.remove(pos);
                            self.changed = true;

                            if group.targets.is_empty() {
                                self.control_groups.retain(|g| g.id != group_id);
                            }
                        }
                    }
                }
                ClientEvent::ControlTargetRemoved(target) => {
                    let mut groups_to_remove = Vec::new();

                    for group in &mut self.control_groups {
                        if let Some(pos) = group.targets.iter().position(|&t| t == target) {
                            group.targets.remove(pos);
                            self.changed = true;

                            if group.targets.is_empty() {
                                groups_to_remove.push(group.id);
                            }
                        }
                    }

                    for group_id in groups_to_remove {
                        self.control_groups.retain(|g| g.id != group_id);
                    }
                }
            }
        }

        Ok(())
    }

    /// Save the configuration to a file.
    pub(crate) fn serialize(&mut self) -> Option<FileConfig> {
        if !mem::take(&mut self.changed) {
            return None;
        }

        let mut config = FileConfig::default();
        config.id = Some(self.id.clone());
        config.ports = self.ports.clone();

        for b in self.buses.values() {
            let mut bus = FileBus {
                id: b.id,
                name: b.name.clone(),
                order: b.order,
                gain: b.gain,
                links: Vec::new(),
            };

            for (link, data) in &b.links {
                let data = FileBusLink {
                    from: link.from,
                    to: link.to,
                    enabled: data.enabled,
                    gain: data.gain,
                    mute: data.mute,
                    solo: data.solo,
                };

                if !data.is_default() {
                    bus.links.push(data);
                }
            }

            config.buses.push(bus);
        }

        for cg in &self.control_groups {
            config.control_groups.push(cg.clone());
        }

        config.ports.sort_by_key(|p| (p.direction, p.order, p.id));
        config.buses.sort_by_key(|b| (b.order, b.id));
        // Keep stable ordering of control groups by id for diff-friendly output.
        config.control_groups.sort_by_key(|g| g.id);
        Some(config)
    }
}

/// Generate a random identifier.
pub(crate) fn random_id() -> String {
    let mut rng = rand::rng();
    let mut id = String::new();

    for _ in 0..16 {
        id.push(ID_ALPHABET[rng.random_range(0..ID_ALPHABET.len())] as char);
    }

    id
}

#[derive(Debug, Clone, Encode, Decode)]
pub(crate) struct Port {
    /// The direction of the port.
    pub(crate) direction: Direction,
    /// The port identifiers.
    pub(crate) id: PortUuid,
    /// Explicit ordering of the port.
    ///
    /// If two order values are equal, the ports are ordered by their id.
    #[musli(default, skip_encoding_if = is_default)]
    pub(crate) order: u32,
    /// The channel the port is assigned to.
    #[musli(default, skip_encoding_if = is_default)]
    pub(crate) channel: Channel,
    /// The color of the port.
    #[musli(default, skip_encoding_if = is_default)]
    pub(crate) color: Color,
    /// The name of the output port.
    pub(crate) name: String,
    /// The volume of the port.
    #[musli(default, skip_encoding_if = is_default)]
    pub(crate) gain: f32,
    /// If the port is muted.
    #[musli(default, skip_encoding_if = is_false)]
    pub(crate) mute: bool,
    /// If the port is soloed.
    #[musli(default, skip_encoding_if = is_false)]
    pub(crate) solo: bool,
}

impl Port {
    pub(crate) fn to_shared(&self) -> shared::Port {
        shared::Port {
            direction: self.direction,
            id: self.id,
            order: self.order,
            name: self.name.clone(),
            channel: self.channel,
            color: self.color,
            state: shared::State {
                gain: self.gain,
                mute: self.mute,
                solo: self.solo,
            },
        }
    }
}

#[derive(Default, Clone, Debug)]
pub(crate) struct BusLink {
    /// Whether the link is enabled or not. Enabled is whether or not it's
    /// checked in the matrix and determines whether the link is in use.
    pub(crate) enabled: bool,
    /// The volume of the port.
    pub(crate) gain: f32,
    /// If the port is muted.
    pub(crate) mute: bool,
    /// If the port is soloed.
    pub(crate) solo: bool,
}

impl BusLink {
    #[inline]
    fn from_shared(shared: &shared::BusLink) -> Self {
        Self {
            enabled: shared.enabled,
            gain: shared.state.gain,
            mute: shared.state.mute,
            solo: shared.state.solo,
        }
    }

    #[inline]
    pub(crate) fn to_shared(&self) -> shared::BusLink {
        shared::BusLink {
            enabled: self.enabled,
            state: shared::State {
                gain: self.gain,
                mute: self.mute,
                solo: self.solo,
            },
        }
    }
}

#[derive(Default, Clone, Debug)]
pub(crate) struct Bus {
    /// The unique id of the bus.
    pub(crate) id: BusUuid,
    /// The name of the bus.
    pub(crate) name: String,
    /// Explicit ordering of the bus.
    pub(crate) order: u32,
    /// Master gain on the bus.
    pub(crate) gain: f32,
    /// Links.
    pub(crate) links: BTreeMap<Link, BusLink>,
}

impl Bus {
    #[inline]
    fn from_shared(bus_id: BusUuid, bus: &shared::Bus) -> Self {
        Self {
            id: bus_id,
            order: bus.order,
            name: bus.name.clone(),
            gain: bus.gain,
            links: BTreeMap::new(),
        }
    }

    #[inline]
    fn from_config(bus: FileBus) -> Self {
        let mut links = BTreeMap::new();

        for link in bus.links {
            links.insert(
                Link::new(link.from, link.to),
                BusLink {
                    enabled: link.enabled,
                    gain: link.gain,
                    mute: link.mute,
                    solo: link.solo,
                },
            );
        }

        Self {
            id: bus.id,
            name: bus.name,
            order: bus.order,
            gain: bus.gain,
            links,
        }
    }
}

#[derive(Default, Clone, Debug, Encode, Decode)]
pub(crate) struct ControlGroup {
    pub(crate) id: ControlGroupUuid,
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub(crate) targets: Vec<ControlTarget>,
}

#[inline]
fn is_one(value: &f32) -> bool {
    *value == 1.0
}

#[inline]
fn is_default<T>(value: &T) -> bool
where
    T: Copy + Default + PartialEq,
{
    *value == T::default()
}

#[inline]
fn is_false(value: &bool) -> bool {
    !*value
}

/// File representation of a link.
#[derive(Default, Clone, Debug, Encode, Decode)]
pub(crate) struct FileBusLink {
    /// The input port the links is connected to.
    pub(crate) from: PortUuid,
    /// The output port the links is connected to.
    pub(crate) to: PortUuid,
    /// Whether the link is enabled or not.
    #[musli(default, skip_encoding_if = is_false)]
    pub(crate) enabled: bool,
    /// The volume of the port.
    #[musli(default, skip_encoding_if = is_one)]
    pub(crate) gain: f32,
    /// If the port is muted.
    #[musli(default, skip_encoding_if = is_false)]
    pub(crate) mute: bool,
    /// If the port is soloed.
    #[musli(default, skip_encoding_if = is_false)]
    pub(crate) solo: bool,
}

impl FileBusLink {
    /// Helper to test if the link has a default value. If so, we don't need to
    /// serialize it.
    #[inline]
    fn is_default(&self) -> bool {
        !self.enabled && self.gain == 1.0 && !self.mute && !self.solo
    }
}

#[derive(Default, Clone, Debug, Encode, Decode)]
pub(crate) struct FileBus {
    pub(crate) id: BusUuid,
    pub(crate) name: String,
    pub(crate) order: u32,
    pub(crate) gain: f32,
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub(crate) links: Vec<FileBusLink>,
}

#[derive(Default, Debug, Encode, Decode)]
pub(crate) struct FileConfig {
    /// The unique identifier for the instance.
    #[musli(default, skip_encoding_if = Option::is_none)]
    id: Option<String>,
    /// Ports.
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    ports: Vec<Port>,
    /// Links.
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    buses: Vec<FileBus>,
    /// Control groups.
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    control_groups: Vec<ControlGroup>,
}

impl FileConfig {
    /// Save the configuration to file.
    pub(crate) fn save(self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let mut f = NamedTempFile::new_in(".")?;
        musli::json::to_writer(&mut f, &self)?;
        f.persist(path)?;
        Ok(())
    }
}
