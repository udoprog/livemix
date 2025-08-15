use core::fmt;

use musli::{Decode, Encode};
use musli_web::api;

/// The identifier of a port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[repr(transparent)]
#[musli(transparent)]
pub struct PortId(u32);

impl PortId {
    /// Construct a new port identifier.
    #[inline]
    pub fn new(id: u32) -> Self {
        Self(id)
    }

    /// Get the index of the port.
    ///
    /// Since it was constructed from a `usize`, it can always be safely coerced
    /// into one.
    #[inline]
    pub fn index(self) -> usize {
        self.0 as usize
    }

    /// Coerce into a `u32`.
    #[inline]
    pub fn into_u32(self) -> u32 {
        self.0
    }
}

impl fmt::Display for PortId {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Set the volume of a port.
#[derive(Debug, Encode, Decode)]
pub struct SetVolumeRequest {
    /// The direction of the port who's volume was modified.
    pub direction: Direction,
    /// The port to set the volume for.
    pub port_id: PortId,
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
pub struct PortAddedEvent {
    /// The direction of the port to add.
    pub direction: Direction,
    /// The identifier of the port.
    pub port_id: PortId,
    /// The name of the port to add.
    pub name: String,
}

/// Add a new port.
#[derive(Debug, Encode, Decode)]
pub struct PortRemovedEvent {
    /// The direction of the port to add.
    pub direction: Direction,
    /// The identifier of the port.
    pub port_id: PortId,
}

#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
pub enum StateBody {
    /// The client is connected.
    Connected,
    /// A client is fully configured.
    Started,
    /// A streamed volume update request.
    SetVolume(SetVolumeRequest),
    /// A port has been added.
    PortAdded(PortAddedEvent),
    /// A port has been removed.
    PortRemoved(PortRemovedEvent),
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
        body<'de> = StateBody;
    }
}
