use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::btree_map::Entry;
use std::fs;
use std::io;
use std::mem;

use anyhow::Result;
use api::{Direction, PortUuid};
use musli::{Decode, Encode};
use rand::Rng;
use tempfile::NamedTempFile;

use crate::SharedClient;
use crate::shared::ClientEvent;

const PATH: &str = "livemix.json";

const ID_ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
const BASE: [u8; 6] = [0xde, 0xad, 0xbe, 0xef, 0x79, 0x86];

#[derive(Debug)]
pub struct Config {
    /// Machine id.
    pub id: String,
    /// Volumes
    pub gains: BTreeMap<(Direction, PortUuid), f32>,
    /// Ports.
    pub ports: Vec<Port>,
    /// Links
    pub links: BTreeSet<(PortUuid, PortUuid)>,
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
                    let ports = state.ports();

                    let Some(p) = ports.get(direction, port_uuid) else {
                        continue;
                    };

                    if let Some(port) = self
                        .ports
                        .iter_mut()
                        .find(|p| p.direction == direction && p.id == port_uuid)
                    {
                        port.name = p.name.clone();
                    } else {
                        self.ports.push(Port {
                            direction,
                            id: port_uuid,
                            name: p.name.clone(),
                        });
                    }

                    self.changed = true;
                }
                ClientEvent::PortRemoved(direction, port_uuid) => {
                    self.ports
                        .retain(|p| p.direction != direction || p.id != port_uuid);
                    self.changed = true;
                }
                ClientEvent::VolumeChanged(direction, port_uuid, gain) => {
                    match self.gains.entry((direction, port_uuid)) {
                        Entry::Occupied(mut e) => {
                            if *e.get() == gain {
                                continue;
                            }

                            if gain == 0.0 {
                                e.remove();
                            } else {
                                e.insert(gain);
                            }

                            self.changed = true;
                        }
                        Entry::Vacant(e) => {
                            if gain != 0.0 {
                                e.insert(gain);
                                self.changed = true;
                            }
                        }
                    }
                }
                ClientEvent::LinkAdded(from, to) => {
                    if self.links.insert((from, to)) {
                        self.changed = true;
                    }
                }
                ClientEvent::LinkRemoved(from, to) => {
                    if self.links.remove(&(from, to)) {
                        self.changed = true;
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

        for ((direction, id), volume) in &self.gains {
            config.gains.push(PortVolume {
                direction: *direction,
                id: *id,
                volume: *volume,
            });
        }

        config.ports = self.ports.clone();
        config.ports.sort_by_key(|p| (p.direction, p.id));

        for &(from, to) in &self.links {
            config.links.push(Link { from, to });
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
            let mut gains = BTreeMap::new();

            for volume in file_config.gains {
                gains.insert((volume.direction, volume.id), volume.volume);
            }

            let ports = file_config.ports;

            let (id, changed) = match file_config.id {
                Some(id) => (id, false),
                None => (random_id(), true),
            };

            let mut links = BTreeSet::new();

            for link in file_config.links {
                links.insert((link.from, link.to));
            }

            Config {
                id,
                gains,
                ports,
                links,
                changed,
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Config {
            id: random_id(),
            gains: BTreeMap::new(),
            ports: Vec::new(),
            links: BTreeSet::new(),
            changed: true,
        },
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

#[derive(Debug, Encode, Decode)]
struct PortVolume {
    /// The port id the volume is associated with.
    direction: Direction,
    /// The port the volume setting is associated with.
    id: PortUuid,
    /// The configured volume.
    volume: f32,
}

#[derive(Debug, Clone, Encode, Decode)]
pub struct Port {
    /// The direction of the port.
    pub direction: Direction,
    /// The port identifiers.
    pub id: PortUuid,
    /// The name of the output port.
    pub name: String,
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
    /// Port gains.
    #[musli(default)]
    gains: Vec<PortVolume>,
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
