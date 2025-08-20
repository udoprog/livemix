use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::mem;

use anyhow::Result;
use api::BusUuid;
use api::{Channel, Direction, PortUuid};
use musli::{Decode, Encode};
use rand::Rng;
use tempfile::NamedTempFile;
use uuid::Uuid;

use crate::SharedClient;
use crate::shared::{self, ClientEvent};

const PATH: &str = "livemix.json";

const ID_ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
const BASE: [u8; 6] = [0xde, 0xad, 0xbe, 0xef, 0x79, 0x86];

#[derive(Default, Clone, Debug, Encode, Decode)]
pub struct PortState {
    /// The volume of the port.
    pub gain: f32,
    /// If the port is muted.
    pub mute: bool,
    /// If the port is soloed.
    pub solo: bool,
}

impl PortState {
    fn from_shared(v: &shared::PortState) -> Self {
        Self {
            gain: v.gain,
            mute: v.mute,
            solo: v.solo,
        }
    }
}

#[derive(Default, Clone, Debug, Encode, Decode)]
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
    #[musli(default, skip_encoding_if = BTreeSet::is_empty)]
    pub links: BTreeSet<(PortUuid, PortUuid)>,
    /// Ports.
    #[musli(default, skip_encoding_if = BTreeMap::is_empty)]
    pub ports: BTreeMap<PortUuid, PortState>,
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
                        port.name = p.name.clone();
                        port.gain = p.gain;
                        port.mute = p.mute;
                        port.solo = p.solo;
                    } else {
                        self.ports.push(Port {
                            direction,
                            id: port_uuid,
                            channel: p.channel,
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
                        self.buses.insert(
                            bus_id,
                            Bus {
                                id: bus_id,
                                order: b.order,
                                name: b.name.clone(),
                                gain: b.gain,
                                links: b.links.iter().cloned().collect(),
                                ports: b
                                    .ports
                                    .iter()
                                    .map(|(key, v)| (*key, PortState::from_shared(v)))
                                    .collect(),
                            },
                        );
                    }

                    self.changed = true;
                }
                ClientEvent::BusPortUpdated(bus_id, port_id) => {
                    let buses = state.shared_buses();

                    let Some(b) = buses.get(&bus_id) else {
                        continue;
                    };

                    let Some(p) = b.ports.get(&port_id) else {
                        continue;
                    };

                    let Some(bus) = self.buses.get_mut(&bus_id) else {
                        continue;
                    };

                    let Some(port) = bus.ports.get_mut(&port_id) else {
                        continue;
                    };

                    port.gain = p.gain;
                    port.mute = p.mute;
                    port.solo = p.solo;
                    self.changed = true;
                }
                ClientEvent::BusRemoved(bus_id) => {
                    if self.buses.remove(&bus_id).is_some() {
                        self.changed = true;
                    }
                }
                ClientEvent::LinkAdded(bus_id, from, to) => {
                    let Some(bus) = self.buses.get_mut(&bus_id) else {
                        continue;
                    };

                    if bus.links.insert((from, to)) {
                        self.changed = true;
                    }
                }
                ClientEvent::LinkRemoved(bus_id, from, to) => {
                    let Some(bus) = self.buses.get_mut(&bus_id) else {
                        continue;
                    };

                    if bus.links.remove(&(from, to)) {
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

        for bus in self.buses.values() {
            config.buses.push(bus.clone());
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
                buses.insert(bus.id, bus);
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
                    links: BTreeSet::new(),
                    ports: BTreeMap::new(),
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

#[derive(Debug, Clone, Encode, Decode)]
pub struct Link {
    /// The input port.
    pub from: PortUuid,
    /// The output port.
    pub to: PortUuid,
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
    buses: Vec<Bus>,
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
