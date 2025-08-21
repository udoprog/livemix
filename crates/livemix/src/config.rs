use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fs;
use std::io;
use std::mem;

use anyhow::Result;
use api::{BusUuid, Channel, Color, Direction, Link, PortUuid};
use musli::{Decode, Encode};
use rand::Rng;
use tempfile::NamedTempFile;
use uuid::Uuid;

use crate::SharedClient;
use crate::shared::{self, ClientEvent};

const PATH: &str = "livemix.json";

const ID_ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
const BASE: [u8; 6] = [0xde, 0xad, 0xbe, 0xef, 0x79, 0x86];

#[derive(Default, Clone, Debug)]
pub struct BusLink {
    /// Whether the link is enabled or not. Enabled is whether or not it's
    /// checked in the matrix and determines whether the link is in use.
    pub enabled: bool,
    /// The volume of the port.
    pub gain: f32,
    /// If the port is muted.
    pub mute: bool,
    /// If the port is soloed.
    pub solo: bool,
}

impl BusLink {
    #[inline]
    fn from_shared(shared: &shared::BusLink) -> Self {
        Self {
            enabled: shared.enabled,
            gain: shared.gain,
            mute: shared.mute,
            solo: shared.solo,
        }
    }

    #[inline]
    pub(crate) fn to_shared(&self) -> shared::BusLink {
        shared::BusLink {
            enabled: self.enabled,
            gain: self.gain,
            mute: self.mute,
            solo: self.solo,
        }
    }
}

#[derive(Default, Clone, Debug)]
pub struct Bus {
    /// The unique id of the bus.
    pub id: BusUuid,
    /// The name of the bus.
    pub name: String,
    /// Explicit ordering of the bus.
    pub order: u32,
    /// Master gain on the bus.
    pub gain: f32,
    /// Links.
    pub links: BTreeMap<Link, BusLink>,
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

#[derive(Debug)]
pub struct Config {
    /// Machine id.
    pub id: String,
    /// Ports.
    pub ports: Vec<Port>,
    /// Buses.
    pub buses: BTreeMap<BusUuid, Bus>,
    /// If the config in-memory has been modified.
    pub changed: bool,
}

impl Config {
    /// Derive a machine id from the configured id.
    pub(crate) fn machine_id(&self) -> [u8; 6] {
        let mut base = BASE;

        for (n, b) in self.id.as_bytes().iter().enumerate() {
            base[n % base.len()] ^= b;
        }

        base
    }

    /// Save the config to a file.
    pub fn update_from_shared(&mut self, client: &SharedClient) -> Result<()> {
        let state = client.shared();

        while let Some(ev) = client.next() {
            match ev {
                ClientEvent::PortUpdated(direction, port_uuid) => {
                    let ports = state.shared_ports();

                    let Some(p) = ports.get(direction, port_uuid) else {
                        continue;
                    };

                    if let Some(port) = self
                        .ports
                        .iter_mut()
                        .find(|p| p.direction == direction && p.id == port_uuid)
                    {
                        port.order = p.order;
                        port.channel = p.channel;
                        port.color = p.color;
                        port.name = p.name.clone();
                        port.gain = p.gain;
                        port.mute = p.mute;
                        port.solo = p.solo;
                    } else {
                        self.ports.push(Port {
                            direction,
                            id: port_uuid,
                            channel: p.channel,
                            color: p.color,
                            order: p.order,
                            name: p.name.clone(),
                            gain: p.gain,
                            mute: p.mute,
                            solo: p.solo,
                        });
                    }

                    self.changed = true;
                }
                ClientEvent::PortRemoved(direction, port_uuid) => {
                    self.ports
                        .retain(|p| p.direction != direction || p.id != port_uuid);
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

                    let Some(state) = b.links.get(&link) else {
                        continue;
                    };

                    let Some(bus) = self.buses.get_mut(&bus_id) else {
                        continue;
                    };

                    match bus.links.entry(link) {
                        Entry::Occupied(mut e) => {
                            let link = e.get_mut();
                            link.enabled = state.enabled;
                            link.gain = state.gain;
                            link.mute = state.mute;
                            link.solo = state.solo;
                            self.changed = true;
                        }
                        Entry::Vacant(e) => {
                            e.insert(BusLink::from_shared(state));
                            self.changed = true;
                        }
                    }
                }
                ClientEvent::LinkRemoved(bus_id, link) => {
                    let Some(bus) = self.buses.get_mut(&bus_id) else {
                        continue;
                    };

                    if bus.links.remove(&link).is_some() {
                        self.changed = true;
                    }
                }
                ClientEvent::PortsReordered(direction) => {
                    let ports = state.shared_ports();
                    let ports = ports.direction(direction);

                    for p in &mut self.ports {
                        if let Some(port) = ports.get(&p.id) {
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
            }
        }

        Ok(())
    }

    /// Save the configuration to a file.
    pub fn serialize(&mut self) -> Option<FileConfig> {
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

        config.ports.sort_by_key(|p| (p.direction, p.order, p.id));
        config.buses.sort_by_key(|b| (b.order, b.id));
        Some(config)
    }
}

/// Load a configuration from default paths.
pub fn from_config() -> Result<Config> {
    let config = match fs::read_to_string(PATH) {
        Ok(data) => {
            let mut out = String::with_capacity(data.len());

            for line in data.split('\n') {
                let line = line.trim();

                if line.starts_with('#') {
                    continue;
                }

                out.push_str(line.trim());
            }

            let file_config: FileConfig = musli::json::from_str(&out)?;
            let ports = file_config.ports;

            let (id, changed) = match file_config.id {
                Some(id) => (id, false),
                None => (random_id(), true),
            };

            let mut buses = BTreeMap::new();

            for bus in file_config.buses {
                buses.insert(bus.id, Bus::from_config(bus));
            }

            Config {
                id,
                ports,
                buses,
                changed,
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let mut config = Config {
                id: random_id(),
                ports: Vec::new(),
                buses: BTreeMap::new(),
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
        Err(e) => return Err(anyhow::Error::new(e)),
    };

    Ok(config)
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
pub struct Port {
    /// The direction of the port.
    pub direction: Direction,
    /// The port identifiers.
    pub id: PortUuid,
    /// Explicit ordering of the port.
    ///
    /// If two order values are equal, the ports are ordered by their id.
    #[musli(default, skip_encoding_if = is_default)]
    pub order: u32,
    /// The channel the port is assigned to.
    #[musli(default, skip_encoding_if = is_default)]
    pub channel: Channel,
    /// The color of the port.
    #[musli(default, skip_encoding_if = is_default)]
    pub color: Color,
    /// The name of the output port.
    pub name: String,
    /// The volume of the port.
    #[musli(default, skip_encoding_if = is_default)]
    pub gain: f32,
    /// If the port is muted.
    #[musli(default, skip_encoding_if = is_false)]
    pub mute: bool,
    /// If the port is soloed.
    #[musli(default, skip_encoding_if = is_false)]
    pub solo: bool,
}

impl Port {
    pub(crate) fn to_shared(&self) -> shared::Port {
        shared::Port {
            order: self.order,
            id: self.id,
            name: self.name.clone(),
            channel: self.channel,
            color: self.color,
            gain: self.gain,
            mute: self.mute,
            solo: self.solo,
        }
    }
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
pub struct FileBusLink {
    /// The input port the links is connected to.
    pub from: PortUuid,
    /// The output port the links is connected to.
    pub to: PortUuid,
    /// Whether the link is enabled or not.
    #[musli(default, skip_encoding_if = is_false)]
    pub enabled: bool,
    /// The volume of the port.
    #[musli(default, skip_encoding_if = is_one)]
    pub gain: f32,
    /// If the port is muted.
    #[musli(default, skip_encoding_if = is_false)]
    pub mute: bool,
    /// If the port is soloed.
    #[musli(default, skip_encoding_if = is_false)]
    pub solo: bool,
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
pub struct FileBus {
    /// The unique id of the bus.
    pub id: BusUuid,
    /// The name of the bus.
    pub name: String,
    /// Explicit ordering of the bus.
    pub order: u32,
    /// Master gain on the bus.
    pub gain: f32,
    /// Ports.
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub links: Vec<FileBusLink>,
}

#[derive(Default, Debug, Encode, Decode)]
pub struct FileConfig {
    /// The unique identifier for the instance.
    #[musli(default, skip_encoding_if = Option::is_none)]
    id: Option<String>,
    /// Ports.
    #[musli(default)]
    ports: Vec<Port>,
    /// Links.
    #[musli(default)]
    buses: Vec<FileBus>,
}

impl FileConfig {
    /// Save the configuration to file.
    pub fn save(self) -> Result<()> {
        tracing::info!("Saving configuration to {PATH}");

        let mut f = NamedTempFile::new_in(".")?;
        musli::json::to_writer(&mut f, &self)?;
        f.persist(PATH)?;
        Ok(())
    }
}
