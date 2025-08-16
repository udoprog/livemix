use std::fmt;
use std::str::FromStr;

use musli::{Decode, Encode};
use musli_web::api;
use uuid::Uuid;
use yew::{
    html::IntoPropValue,
    virtual_dom::{Key, VNode},
};

/// The identifier of a port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[repr(transparent)]
#[musli(transparent)]
pub struct PortUuid(#[musli(with = musli::serde)] Uuid);

impl PortUuid {
    /// Construct a new port identifier.
    #[inline]
    pub fn new(uuid: Uuid) -> Self {
        Self(uuid)
    }
}

impl IntoPropValue<VNode> for PortUuid {
    #[inline]
    fn into_prop_value(self) -> VNode {
        self.0.to_string().into()
    }
}

impl FromStr for PortUuid {
    type Err = uuid::Error;

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(Uuid::from_str(s)?))
    }
}

impl fmt::Display for PortUuid {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl From<PortUuid> for Key {
    #[inline]
    fn from(port: PortUuid) -> Self {
        Key::from(u128::from_ne_bytes(*port.0.as_bytes()))
    }
}

#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Direction {
    /// The port is in the input direction.
    #[musli(Text, name = "in")]
    Input,
    /// The port is in the output direction.
    #[musli(Text, name = "out")]
    Output,
}

/// Set the volume of a port.
#[derive(Debug, Encode, Decode)]
pub struct SetVolumeRequest {
    /// The direction of the port who's volume was modified.
    pub direction: Direction,
    /// The port to set the volume for.
    pub port_id: PortUuid,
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
    pub port_id: PortUuid,
    /// The name of the port to add.
    pub name: String,
}

/// Add a new port.
#[derive(Debug, Encode, Decode)]
pub struct PortRemovedEvent {
    /// The direction of the port to add.
    pub direction: Direction,
    /// The identifier of the port.
    pub port_id: PortUuid,
}

/// Add a new link.
#[derive(Debug, Encode, Decode)]
pub struct AddLinkRequest {
    pub from: PortUuid,
    pub to: PortUuid,
}

#[derive(Debug, Encode, Decode)]
pub struct AddLinkResponse;

/// Remove a link.
#[derive(Debug, Encode, Decode)]
pub struct RemoveLinkRequest {
    pub from: PortUuid,
    pub to: PortUuid,
}

#[derive(Debug, Encode, Decode)]
pub struct RemoveLinkResponse;

/// A link has been added.
#[derive(Debug, Encode, Decode)]
pub struct LinkAddedEvent {
    pub from: PortUuid,
    pub to: PortUuid,
}

/// A link has been removed.
#[derive(Debug, Encode, Decode)]
pub struct LinkRemovedEvent {
    pub from: PortUuid,
    pub to: PortUuid,
}

impl Direction {
    /// Get a short string for the given direction.
    pub fn short(&self) -> &'static str {
        match self {
            Direction::Input => "in",
            Direction::Output => "out",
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
    /// A link has been added.
    LinkAdded(LinkAddedEvent),
    /// A link has been removed.
    LinkRemoved(LinkRemovedEvent),
}

/// Output samples send.
#[derive(Debug, Encode, Decode)]
pub struct SamplesBody {
    /// Input samples collected.
    pub input_samples: Vec<f32>,
    /// Output samples collected.
    pub output_samples: Vec<f32>,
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

    endpoint AddLink {
        request<'de> = AddLinkRequest;
        response<'de> = AddLinkResponse;
    }

    endpoint RemoveLink {
        request<'de> = RemoveLinkRequest;
        response<'de> = RemoveLinkResponse;
    }

    broadcast State {
        body<'de> = StateBody;
    }

    broadcast Samples {
        body<'de> = SamplesBody;
    }
}
