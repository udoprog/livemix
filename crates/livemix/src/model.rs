use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fs;
use std::io;
use std::mem;

use anyhow::Result;
use api::{Direction, PortId};
use musli::{Decode, Encode};
use tempfile::NamedTempFile;

use crate::SharedClient;
use crate::shared::ClientMask;

const PATH: &str = "livemix.json";

#[derive(Default, Debug)]
pub struct Config {
    /// Volumes
    pub port_gains: BTreeMap<(Direction, PortId), f32>,
    /// Ports.
    pub ports: Vec<Port>,
    /// If the config in-memory has been modified.
    pub changed: bool,
}

impl Config {
    /// Save the config to a file.
    pub fn update_from_shared(&mut self, client: &SharedClient) -> Result<()> {
        let state = client.shared();

        for port_id in client.volumes() {
            let Some(volume) = client.volume(port_id) else {
                if self
                    .port_gains
                    .remove(&(Direction::Output, port_id))
                    .is_some()
                {
                    self.changed = true;
                }

                continue;
            };

            match self.port_gains.entry((Direction::Output, port_id)) {
                Entry::Occupied(mut e) => {
                    if *e.get() == volume {
                        continue;
                    }

                    if volume == 0.0 {
                        e.remove();
                    } else {
                        e.insert(volume);
                    }

                    self.changed = true;
                }
                Entry::Vacant(e) => {
                    if volume != 0.0 {
                        e.insert(volume);
                        self.changed = true;
                    }
                }
            }
        }

        let mask = client.mask();

        if mask & ClientMask::PORTS {
            let ports = state.ports();

            for (direction, port_id) in client.modified_ports() {
                if let Some(port) = ports.get(direction, port_id) {
                    self.ports.push(Port {
                        direction,
                        id: port.id,
                        name: port.name.clone(),
                    });
                } else {
                    self.ports
                        .retain(|p| p.id != port_id && p.direction != direction);
                }
            }

            self.changed = true;
        }

        Ok(())
    }

    /// Save the configuration to a file.
    pub fn serialize(&mut self) -> Option<FileConfig> {
        if !mem::take(&mut self.changed) {
            return None;
        }

        let mut config = FileConfig::default();

        for ((direction, port_id), volume) in &self.port_gains {
            config.port_gains.push(PortVolume {
                direction: *direction,
                port_id: *port_id,
                volume: *volume,
            });
        }

        config.ports = self.ports.clone();
        config.ports.sort_by_key(|p| (p.direction, p.id));
        Some(config)
    }
}

/// Load a configuration from default paths.
pub fn from_config() -> Result<Config> {
    let mut config = Config::default();

    match fs::read_to_string(PATH) {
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

            for volume in file_config.port_gains {
                config
                    .port_gains
                    .insert((volume.direction, volume.port_id), volume.volume);
            }

            config.ports = file_config.ports;
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(anyhow::Error::new(e)),
    }

    Ok(config)
}

#[derive(Debug, Encode, Decode)]
struct PortVolume {
    /// The port id the volume is associated with.
    direction: Direction,
    /// The port the volume setting is associated with.
    port_id: PortId,
    /// The configured volume.
    volume: f32,
}

#[derive(Debug, Clone, Encode, Decode)]
pub struct Port {
    /// The direction of the port.
    pub direction: Direction,
    /// The port identifiers.
    pub id: PortId,
    /// The name of the output port.
    pub name: String,
}

#[derive(Default, Debug, Encode, Decode)]
pub struct FileConfig {
    /// Port gains.
    port_gains: Vec<PortVolume>,
    /// Ports.
    ports: Vec<Port>,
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
