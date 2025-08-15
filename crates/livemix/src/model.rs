use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fs;
use std::io;
use std::mem;

use anyhow::Result;
use musli::{Decode, Encode};
use tempfile::NamedTempFile;

use crate::SharedClient;
use crate::shared::ClientMask;

const PATH: &str = "livemix.json";

#[derive(Default, Debug)]
pub struct Config {
    /// Volumes
    pub port_gains: BTreeMap<(Direction, u32), f32>,
    /// Input ports.
    pub input_ports: Vec<Port>,
    /// Output ports.
    pub output_ports: Vec<Port>,
    /// If the config in-memory has been modified.
    pub changed: bool,
}

impl Config {
    /// Save the config to a file.
    pub fn update_from_shared(&mut self, client: &SharedClient) -> Result<()> {
        let Some(state) = client.state() else {
            return Ok(());
        };

        for index in client.volumes() {
            let Some(volume) = client.volume(index) else {
                if self
                    .port_gains
                    .remove(&(Direction::Output, index))
                    .is_some()
                {
                    self.changed = true;
                }

                continue;
            };

            match self.port_gains.entry((Direction::Output, index)) {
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

        if mask & ClientMask::INPUT_PORTS {
            let ports = state.input_ports();

            self.input_ports.clear();

            for port in &*ports {
                self.input_ports.push(Port {
                    name: port.name.clone(),
                });
            }

            self.changed = true;
        }

        if mask & ClientMask::OUTPUT_PORTS {
            let ports = state.output_ports();

            self.output_ports.clear();

            for port in &*ports {
                self.output_ports.push(Port {
                    name: port.name.clone(),
                });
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

        for ((direction, index), volume) in &self.port_gains {
            config.port_gains.push(PortVolume {
                direction: *direction,
                index: *index,
                volume: *volume,
            });
        }

        config.input_ports = self.input_ports.clone();
        config.output_ports = self.output_ports.clone();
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
                    .insert((volume.direction, volume.index), volume.volume);
            }

            config.input_ports = file_config.input_ports;
            config.output_ports = file_config.output_ports;
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(anyhow::Error::new(e)),
    }

    Ok(config)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Encode, Decode)]
pub enum Direction {
    /// The port is in the input direction.
    Input,
    /// The port is in the output direction.
    Output,
}

#[derive(Debug, Encode, Decode)]
struct PortVolume {
    /// The port id the volume is associated with.
    direction: Direction,
    /// The port the volume setting is associated with.
    index: u32,
    /// The configured volume.
    volume: f32,
}

#[derive(Debug, Clone, Encode, Decode)]
pub struct Port {
    /// The name of the output port.
    pub name: String,
}

#[derive(Default, Debug, Encode, Decode)]
pub struct FileConfig {
    /// Port gains.
    port_gains: Vec<PortVolume>,
    /// Input ports.
    input_ports: Vec<Port>,
    /// Output ports.
    output_ports: Vec<Port>,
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
