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

macro_rules! first {
    ($first:literal $(, $_:literal),*) => {
        $first
    };
}

macro_rules! channels {
    (
        $(#[doc = $doc:literal])*
        $vis:vis enum $name:ident {
            $(
                $(#[doc = $variant_doc:literal])*
                #[prop = $variant_prop:literal, title = $variant_title:literal $(, repr = $variant_repr:literal)?]
                $(#[$($variant_meta:meta)*])?
                $variant:ident
            ),*

            $(,)?
        }
    ) => {
        /// A channel mapping for a port.
        #[derive(Default, Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name {
            $(
                $(#[doc = $variant_doc])*
                $(#[$($variant_meta)*])*
                #[musli(Text, name = $variant_prop)]
                $variant,
            )*
        }

        impl $name {
            /// Get the title of the channel.
            pub fn title(&self) -> &'static str {
                match self {
                    $(Self::$variant => $variant_title,)*
                }
            }

            /// Get the channel as a string used when writing as a pipewire property.
            pub fn as_prop_value(&self) -> &str {
                match self {
                    $(Self::$variant => $variant_prop,)*
                }
            }

            /// Get the short human readable name of this channel.
            pub fn as_repr(&self) -> &'static str {
                match self {
                    $(
                        Self::$variant => first!($($variant_repr,)* $variant_prop),
                    )*
                }
            }
        }
    }
}

channels! {
    /// A channel mapping for a port.
    pub enum Channel {
        /// N/A, silent.
        #[prop = "NA", title = "Silent", repr = "∅"]
        #[default]
        Silent,
        /// mono stream.
        #[prop = "MONO", title = "Mono stream"]
        Mono,
        /// front left.
        #[prop = "FL", title = "Front Left"]
        FrontLeft,
        /// front right.
        #[prop = "FR", title = "Front Right"]
        FrontRight,
        /// front center.
        #[prop = "FC", title = "Front Center"]
        FrontCenter,
        /// LFE.
        #[prop = "LFE", title = "LFE"]
        LFE,
        /// side left.
        #[prop = "SL", title = "Side Left"]
        SideLeft,
        /// side right.
        #[prop = "SR", title = "Side Right"]
        SideRight,
        /// front left center.
        #[prop = "FLC", title = "Front Left Center"]
        FrontLeftCenter,
        /// front right center.
        #[prop = "FRC", title = "Front Right Center"]
        FrontRightCenter,
        /// rear center.
        #[prop = "RC", title = "Rear Center"]
        RightCenter,
        /// rear left.
        #[prop = "RL", title = "Rear Left"]
        RearLeft,
        /// rear right.
        #[prop = "RR", title = "Rear Right"]
        RearRight,
        /// top center.
        #[prop = "TC", title = "Top Center"]
        TopCenter,
        /// top front left.
        #[prop = "TFL", title = "Top front Left"]
        TopFrontLeft,
        /// top front center.
        #[prop = "TFC", title = "Top front Center"]
        TopFrontCenter,
        /// top front right.
        #[prop = "TFR", title = "Top front Right"]
        TopFrontRight,
        /// top rear left.
        #[prop = "TRL", title = "Top Rear Left"]
        TopRightLeft,
        /// top rear center.
        #[prop = "TRC", title = "Top Rear Center"]
        TopRightightCenter,
        /// top rear right.
        #[prop = "TRR", title = "Top Rear Right"]
        TopRightRight,
        /// rear left center.
        #[prop = "RLC", title = "Rear Left Center"]
        RearLeftCenter,
        /// rear right center.
        #[prop = "RRC", title = "Rear Right Center"]
        RearRightCenter,
        /// front left wide.
        #[prop = "FLW", title = "Front Left Wide"]
        FrontLeftWide,
        /// front right wide.
        #[prop = "FRW", title = "Front Right Wide"]
        FrontRightWide,
        /// LFE 2.
        #[prop = "LFE2", title = "LFE 2"]
        LFE2,
        /// front left high.
        #[prop = "FLH", title = "Front Left high"]
        FrontLeftHigh,
        /// front center high.
        #[prop = "FCH", title = "Front Center high"]
        FrontCenterHigh,
        /// front right high.
        #[prop = "FRH", title = "Front Right high"]
        FrontRightHigh,
        /// top front left center.
        #[prop = "TFLC", title = "Top front Left Center"]
        TopFrontLeftCenter,
        /// top front right center.
        #[prop = "TFRC", title = "Top front Right Center"]
        TopFrontRightCenter,
        /// top side left.
        #[prop = "TSL", title = "Top side Left"]
        TopSideLeft,
        /// top side right.
        #[prop = "TSR", title = "Top side Right"]
        TopSideRight,
        /// left LFE.
        #[prop = "LLFE", title = "Left LFE"]
        LeftLFE,
        /// right LFE.
        #[prop = "RLFE", title = "Right LFE"]
        RightLFE,
        /// bottom center.
        #[prop = "BC", title = "Bottom Center"]
        BottomCenter,
        /// bottom left center.
        #[prop = "BLC", title = "Bottom Left Center"]
        BottomLeftCenter,
        /// bottom right center.
        #[prop = "BRC", title = "Bottom Right Center"]
        BottomRightCenter,
    }
}

impl Channel {
    /// List of common channels available for quick selection.
    pub const COMMON: [Channel; 3] = [Channel::Mono, Channel::FrontLeft, Channel::FrontRight];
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
