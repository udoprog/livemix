use musli::{Decode, Encode};
use musli_web::api;

/// Set the volume of a port.
#[derive(Debug, Encode, Decode)]
pub struct SetVolumeRequest {
    /// The port to set the volume for.
    pub port_id: u32,
    /// The gain to set.
    pub volume: f32,
}

/// Add a new port.
#[derive(Debug, Encode, Decode)]
pub struct AddPortRequest {
    /// The direction of the port to add.
    pub direction: Direction,
}

/// Add a new port.
#[derive(Debug, Encode, Decode)]
pub struct PortAddedEvent<'de> {
    /// The name of the port to add.
    pub name: &'de str,
    /// The direction of the port to add.
    pub direction: Direction,
}

#[derive(Debug, Encode, Decode)]
pub enum Direction {
    /// The port is in the input direction.
    Input,
    /// The port is in the output direction.
    Output,
}

impl Direction {
    /// Get a short string for the given direction.
    pub fn short(&self) -> &'static str {
        match self {
            Direction::Input => "input",
            Direction::Output => "output",
        }
    }
}

#[derive(Debug, Encode, Decode)]
pub struct AddPortResponse;

/// Empty response after a volume change has been processed.
#[derive(Debug, Encode, Decode)]
pub struct SetVolumeResponse;

/// Message sent when initialy connecting to the server, sending over the state
/// to the client.
#[derive(Debug, Encode, Decode)]
pub enum StateBody<'de> {
    /// The client is connected.
    Connected,
    /// A client is fully configured.
    Started,
    /// A streamed volume update request.
    SetVolume(SetVolumeRequest),
    /// A port has been added.
    PortAdded(PortAddedEvent<'de>),
}

api::define! {
    endpoint SetVolume {
        request = SetVolumeRequest;
        response<'de> = SetVolumeResponse;
    }

    endpoint AddPort {
        request<'de> = AddPortRequest;
        response<'de> = AddPortResponse;
    }

    broadcast State {
        body<'de> = StateBody<'de>;
    }
}
