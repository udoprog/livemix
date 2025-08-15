use std::fs;
use std::io;

use anyhow::Result;
use musli::{Decode, Encode};

/// Load a configuration from default paths.
pub fn from_config() -> Result<Config> {
    const PATH: &str = "livemix.json";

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

            musli::json::from_str(&out)?
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Config::default(),
        Err(e) => return Err(anyhow::Error::new(e)),
    };

    Ok(config)
}

#[derive(Debug, Clone, Encode, Decode)]
pub struct Port {
    /// The name of the output port.
    pub name: String,
}

#[derive(Default, Debug, Clone, Encode, Decode)]
pub struct Config {
    /// Input ports.
    pub input_ports: Vec<Port>,
    /// Output ports.
    pub output_ports: Vec<Port>,
}
