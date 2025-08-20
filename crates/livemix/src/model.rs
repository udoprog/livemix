use std::collections::btree_map::Entry;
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

use crate::SharedClient;
use crate::shared::ClientEvent;

const PATH: &str = "livemix.json";

const ID_ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
const BASE: [u8; 6] = [0xde, 0xad, 0xbe, 0xef, 0x79, 0x86];

#[derive(Default, Debug)]
pub struct Bus {
    /// Master gain on the bus.
    pub gain: f32,
    /// Links
    pub links: BTreeSet<(PortUuid, PortUuid)>,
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
                        port.volume = p.volume;
                        port.mute = p.mute;
                        port.solo = p.solo;
                    } else {
                        self.ports.push(Port {
                            direction,
                            id: port_uuid,
                            channel: p.channel,
                            order: p.order,
                            name: p.name.clone(),
                            volume: p.volume,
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

                    let Some(bus) = buses.get(&bus_id) else {
                        continue;
                    };

                    match self.buses.entry(bus_id) {
                        Entry::Vacant(e) => {
                            e.insert(Bus {
                                gain: bus.gain,
                                links: bus.links.iter().cloned().collect(),
                            });

                            self.changed = true;
                        }
                        Entry::Occupied(e) => {
                            // Update fields of the bus.
                            let e = e.into_mut();

                            if e.gain != bus.gain {
                                e.gain = bus.gain;
                                self.changed = true;
                            }
                        }
                    }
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

                    if !bus.links.insert((from, to)) {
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
        config.ports.sort_by_key(|p| (p.direction, p.order, p.id));

        if let Some(main) = self.buses.get(&BusUuid::MAIN) {
            for &(from, to) in &main.links {
                config.links.push(Link { from, to });
            }
        }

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

            let mut links = BTreeSet::new();

            for link in file_config.links {
                links.insert((link.from, link.to));
            }

            let mut buses = BTreeMap::new();
            buses.insert(BusUuid::MAIN, Bus { gain: 1.0, links });

            Config {
                id,
                ports,
                buses,
                changed,
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let mut buses = BTreeMap::new();
            buses.insert(
                BusUuid::MAIN,
                Bus {
                    gain: 1.0,
                    links: BTreeSet::new(),
                },
            );

            Config {
                id: random_id(),
                ports: Vec::new(),
                buses,
                changed: true,
            }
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
    /// The channel the port is assigned to.
    #[musli(default, skip_encoding_if = is_default)]
    pub channel: Channel,
    /// Explicit ordering of the port.
    ///
    /// If two order values are equal, the ports are ordered by their id.
    #[musli(default, skip_encoding_if = is_default)]
    pub order: u32,
    /// The name of the output port.
    pub name: String,
    /// The volume of the port.
    #[musli(default, skip_encoding_if = is_default)]
    pub volume: f32,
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
    links: Vec<Link>,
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
