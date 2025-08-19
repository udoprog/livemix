use std::fmt;
use std::str::FromStr;

use musli::{Decode, Encode};
use musli_web::api;
use uuid::Uuid;
use yew::{
    html::IntoPropValue,
    virtual_dom::{Key, VNode},
};

api::define! {
    endpoint SetVolume {
        request = SetVolumeRequest;
        response<'de> = Empty;
    }

    endpoint SetMute {
        request = SetMuteRequest;
        response<'de> = Empty;
    }

    endpoint SetSolo {
        request = SetSoloRequest;
        response<'de> = Empty;
    }

    endpoint AddPort {
        request<'de> = AddPortRequest<'de>;
        response<'de> = Empty;
    }

    endpoint EditPort {
        request<'de> = EditPortRequest<'de>;
        response<'de> = Empty;
    }

    endpoint RemovePort {
        request<'de> = RemovePortRequest;
        response<'de> = Empty;
    }

    endpoint ReorderPort {
        request<'de> = ReorderPortRequest;
        response<'de> = Empty;
    }

    endpoint AddLink {
        request<'de> = AddLinkRequest;
        response<'de> = Empty;
    }

    endpoint RemoveLink {
        request<'de> = RemoveLinkRequest;
        response<'de> = Empty;
    }

    broadcast State {
        body<'de> = StateBody;
    }

    broadcast Samples {
        body<'de> = SamplesBody;
    }
}

/// The identifier of a port.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[repr(transparent)]
#[musli(transparent)]
pub struct PortUuid(#[musli(with = musli::serde)] Uuid);

impl PortUuid {
    /// An empty port identifier.
    pub const EMPTY: Self = Self(Uuid::nil());

    /// Construct a new port identifier.
    #[inline]
    pub fn new(uuid: Uuid) -> Self {
        Self(uuid)
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_nil()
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

impl Direction {
    /// Basis to use for port name.
    #[inline]
    pub fn port_name(&self) -> &'static str {
        match self {
            Direction::Input => "input",
            Direction::Output => "output",
        }
    }

    /// Long description.
    #[inline]
    pub fn long(self) -> &'static str {
        match self {
            Direction::Input => "Input",
            Direction::Output => "Output",
        }
    }
}

impl fmt::Display for Direction {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Direction::Input => write!(f, "in"),
            Direction::Output => write!(f, "out"),
        }
    }
}

impl FromStr for Direction {
    type Err = ();

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "in" => Ok(Direction::Input),
            "out" => Ok(Direction::Output),
            _ => Err(()),
        }
    }
}

/// A channel mapping for a port.
#[derive(Default, Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Channel {
    #[musli(Text, name = "none")]
    #[default]
    None,
    #[musli(Text, name = "FL")]
    FrontLeft,
    #[musli(Text, name = "FR")]
    FrontRight,
}

impl Channel {
    /// Get the channel as a string.
    pub fn as_str(&self) -> &str {
        match self {
            Channel::None => "",
            Channel::FrontLeft => "FL",
            Channel::FrontRight => "FR",
        }
    }

    /// Get the short human readable name of this channel.
    pub fn short(&self) -> &'static str {
        match self {
            Channel::None => "∅",
            Channel::FrontLeft => "FL",
            Channel::FrontRight => "FR",
        }
    }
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

/// Empty response after a volume change has been processed.
#[derive(Debug, Encode, Decode)]
pub struct Empty;

/// Set the muted state of a port.
#[derive(Debug, Encode, Decode)]
pub struct SetMuteRequest {
    /// The direction of the port who's volume was modified.
    pub direction: Direction,
    /// The port to set the volume for.
    pub port_id: PortUuid,
    /// The mute state to set.
    pub mute: bool,
}

/// Set the solo state of a port.
#[derive(Debug, Encode, Decode)]
pub struct SetSoloRequest {
    /// The direction of the port who's volume was modified.
    pub direction: Direction,
    /// The port to set the volume for.
    pub port_id: PortUuid,
    /// The solo state to set.
    pub solo: bool,
}

/// Empty response after a volume change has been processed.
#[derive(Debug, Encode, Decode)]
pub struct SetSoloResponse;

/// Set the volume of a port.
#[derive(Debug, Encode, Decode)]
pub struct UpdatePortEvent {
    /// The direction of the port who's volume was modified.
    pub direction: Direction,
    /// The port to set the volume for.
    pub port_id: PortUuid,
    /// The order of the port.
    pub order: u32,
    /// The name of the port.
    pub name: String,
    /// The channel the port belongs to.
    pub channel: Channel,
    /// The gain to set.
    pub volume: f32,
    /// Whether the port is muted.
    pub mute: bool,
    /// Whether the port is soloed.
    pub solo: bool,
}

/// Update the order of a collection of ports.
#[derive(Debug, Encode, Decode)]
pub struct OrderEvent {
    /// The direction of the port who's volume was modified.
    pub direction: Direction,
    /// Port orders to update.
    pub orders: Vec<(PortUuid, u32)>,
}

/// Add a new port.
#[derive(Debug, Encode, Decode)]
pub struct AddPortRequest<'de> {
    /// The direction of the port to add.
    pub direction: Direction,
    /// The name of the port to add.
    pub name: &'de str,
    /// Channel to add port to.
    pub channel: Channel,
}

/// Remove a port.
#[derive(Debug, Encode, Decode)]
pub struct RemovePortRequest {
    /// The direction of the port to add.
    pub direction: Direction,
    /// The port to remove.
    pub port_id: PortUuid,
}

/// Remove a port.
#[derive(Debug, Encode, Decode)]
pub struct ReorderPortRequest {
    /// The direction of the port to add.
    pub direction: Direction,
    /// The port to remove.
    pub port_id: PortUuid,
    /// Where to move the port.
    pub delta: i32,
}

/// Rename a port.
#[derive(Debug, Encode, Decode)]
pub struct EditPortRequest<'de> {
    /// The direction of the port to add.
    pub direction: Direction,
    /// The port to rename.
    pub port_id: PortUuid,
    /// Name to set.
    pub name: &'de str,
    /// Channel to set.
    pub channel: Channel,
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

/// Remove a link.
#[derive(Debug, Encode, Decode)]
pub struct RemoveLinkRequest {
    pub from: PortUuid,
    pub to: PortUuid,
}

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

/// Message sent when initialy connecting to the server, sending over the state
/// to the client.
#[derive(Debug, Encode, Decode)]
pub enum StateBody {
    /// The client is connected.
    Connected,
    /// A client is fully configured.
    Started,
    /// A streamed volume update request.
    PortUpdated(UpdatePortEvent),
    /// A port has been removed.
    PortRemoved(PortRemovedEvent),
    /// A link has been added.
    LinkAdded(LinkAddedEvent),
    /// A link has been removed.
    LinkRemoved(LinkRemovedEvent),
    /// Update ports order.
    Order(OrderEvent),
}

/// Output samples send.
#[derive(Debug, Encode, Decode)]
pub struct SamplesBody {
    /// Input samples collected.
    pub input_samples: Vec<(PortUuid, f32)>,
    /// Output samples collected.
    pub output_samples: Vec<(PortUuid, f32)>,
}
