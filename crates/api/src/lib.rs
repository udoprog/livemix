use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use musli::mode::{Binary, Text};
use musli::{Allocator, Context, Decode, Decoder, Encode, Encoder};
use musli_web::api;
use uuid::Uuid;
use yew::html::IntoPropValue;
use yew::virtual_dom::{Key, VNode};

api::define! {
    endpoint UpdateState {
        request = UpdateStateRequest;
        response<'de> = Empty;
    }

    endpoint AddPort {
        request<'de> = AddPortRequest<'de>;
        response<'de> = Empty;
    }

    endpoint UpdatePort {
        request<'de> = UpdatePortRequest<'de>;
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

    endpoint AddBus {
        request<'de> = AddBusRequest<'de>;
        response<'de> = Empty;
    }

    endpoint UpdateBus {
        request<'de> = UpdateBusRequest<'de>;
        response<'de> = Empty;
    }

    endpoint RemoveBus {
        request<'de> = RemoveBusRequest;
        response<'de> = Empty;
    }

    endpoint ReorderBus {
        request<'de> = ReorderBusRequest;
        response<'de> = Empty;
    }

    endpoint EnableLink {
        request<'de> = EnableLinkRequest;
        response<'de> = Empty;
    }

    endpoint CreateControlGroup {
        request<'de> = CreateControlGroupRequest;
        response<'de> = Empty;
    }

    endpoint UpdateControlGroup {
        request<'de> = UpdateControlGroupRequest;
        response<'de> = Empty;
    }

    endpoint RemoveControlGroup {
        request<'de> = RemoveControlGroupRequest;
        response<'de> = Empty;
    }

    broadcast State {
        body<'de> = Event;
    }

    broadcast Samples {
        body<'de> = SamplesBody;
    }
}

macro_rules! uuid {
    (
        $(
            $(#[doc = $doc:literal])*
            $vis:vis struct $name:ident;
        )*
    ) => {
        $(
            $(#[doc = $doc])*
            #[derive(Default, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
            #[repr(transparent)]
            #[musli(transparent)]
            $vis struct $name(#[musli(with = musli::serde)] ::uuid::Uuid);

            impl $name {
                /// An empty port identifier.
                $vis const EMPTY: Self = Self(::uuid::Uuid::nil());

                /// Construct a new port identifier.
                #[inline]
                $vis fn new(uuid: ::uuid::Uuid) -> Self {
                    Self(uuid)
                }

                #[inline]
                $vis fn is_empty(&self) -> bool {
                    self.0.is_nil()
                }
            }

            impl IntoPropValue<VNode> for $name {
                #[inline]
                fn into_prop_value(self) -> VNode {
                    self.0.to_string().into()
                }
            }

            impl FromStr for $name {
                type Err = uuid::Error;

                #[inline]
                fn from_str(s: &str) -> Result<Self, Self::Err> {
                    Ok(Self(Uuid::from_str(s)?))
                }
            }

            impl fmt::Display for $name {
                #[inline]
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    self.0.fmt(f)
                }
            }

            impl From<$name> for Key {
                #[inline]
                fn from(port: $name) -> Self {
                    Key::from(u128::from_ne_bytes(*port.0.as_bytes()))
                }
            }
        )*
    };
}

uuid! {
    /// The global identifier of a port.
    pub struct PortUuid;
    /// The global identifier of a bus.
    pub struct BusUuid;
    /// Control group.
    pub struct ControlGroupUuid;
}

/// The target of a control group.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type")]
pub enum ControlTarget {
    #[musli(Text, name = "port")]
    Port { id: PortUuid },
    #[musli(Text, name = "bus-link")]
    BusLink { id: BusUuid, link: Link },
}

/// The target of a sample.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type")]
pub enum SampleTarget {
    #[musli(Text, name = "port")]
    Port { id: PortUuid },
    #[musli(Text, name = "bus-link")]
    BusLink { id: BusUuid, link: Link },
}

/// A link.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Binary, packed)]
pub struct Link {
    /// The input port the link is from.
    pub from: PortUuid,
    /// The output port the link is to.
    pub to: PortUuid,
}

impl Link {
    /// Construct a new link.
    #[inline]
    pub fn new(from: PortUuid, to: PortUuid) -> Self {
        Self { from, to }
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

    /// Get a short string for the given direction.
    ///
    /// This is the same that's used when parsing the direction from a string.
    #[inline]
    pub fn short(&self) -> &'static str {
        match self {
            Direction::Input => "in",
            Direction::Output => "out",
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

/// An aux port.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct AuxPort(u32);

impl AuxPort {
    /// Raw value that the first `0` port is mapped to.
    const BASE: u32 = 0x1000;
    /// Max allowed value.
    const MAX: u32 = 0x1000;

    /// Create a new aux port.
    #[inline]
    pub const fn new(value: u32) -> Option<Self> {
        if value < Self::MAX {
            Some(Self(value))
        } else {
            None
        }
    }

    /// Get the value of the aux port.
    #[inline]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl fmt::Display for AuxPort {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug)]
#[non_exhaustive]
pub struct InvalidAuxError;

impl fmt::Display for InvalidAuxError {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Invalid aux port value")
    }
}

impl core::error::Error for InvalidAuxError {}

impl FromStr for AuxPort {
    type Err = InvalidAuxError;

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let Ok(value) = s.parse::<u32>() else {
            return Err(InvalidAuxError);
        };

        match Self::new(value) {
            Some(port) => Ok(port),
            None => Err(InvalidAuxError),
        }
    }
}

macro_rules! channels {
    (
        $(#[doc = $doc:literal])*
        $vis:vis enum $name:ident {
            $(#[doc = $aux_doc:literal])*
            $aux:ident($aux_ty:ty),
            $(
                $(#[doc = $variant_doc:literal])*
                #[prop = $variant_prop:literal, value = $variant_value:literal, title = $variant_title:literal $(, repr = $variant_repr:literal)?]
                $(#[$($variant_meta:meta)*])?
                $variant:ident
            ),*

            $(,)?
        }
    ) => {
        /// A channel mapping for a port.
        #[derive(Default, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name {
            $(
                $(#[doc = $variant_doc])*
                #[doc = ""]
                #[doc = concat!(" ", $variant_title)]
                $(#[$($variant_meta)*])*
                $variant,
            )*
            $(#[doc = $aux_doc])*
            $aux($aux_ty),
        }

        impl $name {
            /// Get the title of the channel.
            pub fn title(&self) -> Cow<'static, str> {
                match self {
                    $(Self::$variant => Cow::Borrowed($variant_title),)*
                    Self::$aux(n) => Cow::Owned(format!("Aux Channel {n}")),
                }
            }

            /// Get the channel as a string used when writing as a pipewire property.
            pub fn as_prop_value(&self) -> Cow<'static, str> {
                match self {
                    $(Self::$variant => Cow::Borrowed($variant_prop),)*
                    Self::$aux(n) => Cow::Owned(format!("AUX{n}")),
                }
            }

            /// Get the short human readable name of this channel.
            pub fn as_repr(&self) -> Cow<'static, str> {
                match self {
                    $(
                        Self::$variant => Cow::Borrowed(first!($($variant_repr,)* $variant_prop)),
                    )*
                    Self::$aux(n) => Cow::Owned(format!("AUX{n}")),
                }
            }
        }

        impl Encode<Binary> for $name {
            type Encode = Self;

            const IS_BITWISE_ENCODE: bool = false;

            #[inline]
            fn encode<E>(&self, encoder: E) -> Result<(), E::Error>
            where
                E: Encoder<Mode = Binary>,
            {
                match *self {
                    $(
                        Self::$variant => {
                            const VALUE: u32 = $variant_value;
                            VALUE.encode(encoder)
                        }
                    )*
                    Self::$aux(value) => {
                        (<$aux_ty>::BASE + value.get()).encode(encoder)
                    },
                }
            }

            #[inline]
            fn as_encode(&self) -> &Self::Encode {
                self
            }
        }

        impl Encode<Text> for $name {
            type Encode = Self;

            const IS_BITWISE_ENCODE: bool = false;

            #[inline]
            fn encode<E>(&self, encoder: E) -> Result<(), E::Error>
            where
                E: Encoder<Mode = Text>,
            {
                match *self {
                    $(Self::$variant => $variant_prop.encode(encoder),)*
                    Self::Aux(n) => encoder.collect_string(&format_args!("AUX{n}")),
                }
            }

            #[inline]
            fn as_encode(&self) -> &Self::Encode {
                self
            }
        }

        impl<'de, A> Decode<'de, Binary, A> for $name
        where
            A: Allocator,
        {
            const IS_BITWISE_DECODE: bool = false;

            #[inline]
            fn decode<D>(decoder: D) -> Result<Self, D::Error>
            where
                D: Decoder<'de>,
            {
                let cx = decoder.cx();
                let value = u32::decode(decoder)?;

                if let Some(value) = value.checked_sub(<$aux_ty>::BASE) && let Some(value) = <$aux_ty>::new(value) {
                    return Ok(Self::$aux(value));
                }

                match value {
                    $($variant_value => return Ok(Self::$variant),)*
                    _ => Err(cx.message(format_args!("Unknown binary channel value {value}"))),
                }
            }
        }

        impl<'de, A> Decode<'de, Text, A> for $name
        where
            A: Allocator,
        {
            const IS_BITWISE_DECODE: bool = false;

            #[inline]
            fn decode<D>(decoder: D) -> Result<Self, D::Error>
            where
                D: Decoder<'de>,
            {
                let cx = decoder.cx();

                decoder.decode_unsized(|string: &str| {
                    if let Some(rest) = string.strip_prefix("AUX") {
                        let Ok(value) = rest.parse::<u32>() else {
                            return Err(cx.message(&format_args!("Expected AUX number, got {rest}")));
                        };

                        let Some(value) = <$aux_ty>::new(value) else {
                            return Err(cx.message(&format_args!("Invalid AUX channel value {value}")));
                        };

                        return Ok(Self::$aux(value));
                    }

                    match string {
                        $($variant_prop => Ok(Self::$variant),)*
                        fallback => Err(cx.message(&format_args!("Unknown channel {fallback}"))),
                    }
                })
            }
        }
    }
}

channels! {
    /// A channel mapping for a port.
    pub enum Channel {
        /// An aux port.
        Aux(AuxPort),
        /// Unspecified.
        #[prop = "UNKNOWN", value = 0, title = "No Channel", repr = "?"]
        #[default]
        Unknown,
        /// N/A, silent.
        #[prop = "NA", value = 1, title = "Silent", repr = "∅"]
        Silent,
        #[prop = "MONO", value = 2, title = "Mono Stream"]
        Mono,
        #[prop = "FL", value = 3, title = "Front Left"]
        FrontLeft,
        #[prop = "FR", value = 4, title = "Front Right"]
        FrontRight,
        #[prop = "FC", value = 5, title = "Front Center"]
        FrontCenter,
        #[prop = "LFE", value = 6, title = "LFE"]
        LFE,
        #[prop = "SL", value = 7, title = "Side Left"]
        SideLeft,
        #[prop = "SR", value = 8, title = "Side Right"]
        SideRight,
        #[prop = "FLC", value = 9, title = "Front Left Center"]
        FrontLeftCenter,
        #[prop = "FRC", value = 10, title = "Front Right Center"]
        FrontRightCenter,
        #[prop = "RC", value = 11, title = "Rear Center"]
        RightCenter,
        #[prop = "RL", value = 12, title = "Rear Left"]
        RearLeft,
        #[prop = "RR", value = 13, title = "Rear Right"]
        RearRight,
        #[prop = "TC", value = 14, title = "Top Center"]
        TopCenter,
        #[prop = "TFL", value = 15, title = "Top Front Left"]
        TopFrontLeft,
        #[prop = "TFC", value = 16, title = "Top Front Center"]
        TopFrontCenter,
        #[prop = "TFR", value = 17, title = "Top Front Right"]
        TopFrontRight,
        #[prop = "TRL", value = 18, title = "Top Rear Left"]
        TopRightLeft,
        #[prop = "TRC", value = 19, title = "Top Rear Center"]
        TopRightightCenter,
        #[prop = "TRR", value = 20, title = "Top Rear Right"]
        TopRightRight,
        #[prop = "RLC", value = 21, title = "Rear Left Center"]
        RearLeftCenter,
        #[prop = "RRC", value = 22, title = "Rear Right Center"]
        RearRightCenter,
        #[prop = "FLW", value = 23, title = "Front Left Wide"]
        FrontLeftWide,
        #[prop = "FRW", value = 24, title = "Front Right Wide"]
        FrontRightWide,
        #[prop = "LFE2", value = 25, title = "LFE 2"]
        LFE2,
        #[prop = "FLH", value = 26, title = "Front Left high"]
        FrontLeftHigh,
        #[prop = "FCH", value = 27, title = "Front Center high"]
        FrontCenterHigh,
        #[prop = "FRH", value = 28, title = "Front Right high"]
        FrontRightHigh,
        #[prop = "TFLC", value = 29, title = "Top Front Left Center"]
        TopFrontLeftCenter,
        #[prop = "TFRC", value = 30, title = "Top Front Right Center"]
        TopFrontRightCenter,
        #[prop = "TSL", value = 31, title = "Top side Left"]
        TopSideLeft,
        #[prop = "TSR", value = 32, title = "Top side Right"]
        TopSideRight,
        #[prop = "LLFE", value = 33, title = "Left LFE"]
        LeftLFE,
        #[prop = "RLFE", value = 34, title = "Right LFE"]
        RightLFE,
        #[prop = "BC", value = 35, title = "Bottom Center"]
        BottomCenter,
        #[prop = "BLC", value = 36, title = "Bottom Left Center"]
        BottomLeftCenter,
        #[prop = "BRC", value = 37, title = "Bottom Right Center"]
        BottomRightCenter,
    }
}

#[derive(Debug)]
pub struct ParseColorError;

impl fmt::Display for ParseColorError {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter) -> std::fmt::Result {
        write!(f, "Failed to parse color")
    }
}

impl core::error::Error for ParseColorError {}

/// A RGBA color.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Color(u32);

impl Color {
    const BLACK: Color = Color::new(0, 0, 0, 255);

    #[inline]
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self((r as u32) | (g as u32) << 8 | (b as u32) << 16 | (a as u32) << 24)
    }

    /// Returns the red component of the color.
    pub fn red(&self) -> u8 {
        (self.0 >> 0) as u8
    }

    /// Returns the green component of the color.
    pub fn green(&self) -> u8 {
        (self.0 >> 8) as u8
    }

    /// Returns the blue component of the color.
    pub fn blue(&self) -> u8 {
        (self.0 >> 16) as u8
    }

    /// Returns the alpha component of the color.
    pub fn alpha(&self) -> u8 {
        (self.0 >> 24) as u8
    }

    /// Coerce into a border style.
    pub fn border_style(&self) -> String {
        if *self != Self::BLACK {
            format!("border-color: {};", self)
        } else {
            format!("border-color: #00000000;")
        }
    }

    /// Get the luminance of the color.
    pub fn luminance(&self) -> u8 {
        let mut v = (0.2126f32 * (self.red() as f32)
            + 0.7152f32 * (self.green() as f32)
            + 0.0722f32 * (self.blue() as f32))
            .round();

        if v < 0.0 {
            v = 0.0;
        }

        if v > 255.0 {
            v = 255.0;
        }

        v as u8
    }
}

impl Default for Color {
    #[inline]
    fn default() -> Self {
        Self((0xff as u32) << 24)
    }
}

impl FromStr for Color {
    type Err = ParseColorError;

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let Some(rest) = s.strip_prefix('#') else {
            return Err(ParseColorError);
        };

        // Parse hex color codes like rgb, rrggbb, rrggbbaa that is compatible with css and pack them into a u32.

        let r;
        let g;
        let b;
        let a;

        'ok: {
            if rest.len() == 6 {
                r = &rest[0..2];
                g = &rest[2..4];
                b = &rest[4..6];
                a = "ff";
                break 'ok;
            }

            if rest.len() == 8 {
                r = &rest[0..2];
                g = &rest[2..4];
                b = &rest[4..6];
                a = &rest[6..8];
                break 'ok;
            }

            return Err(ParseColorError);
        };

        let Ok(r) = u8::from_str_radix(r, 16) else {
            return Err(ParseColorError);
        };

        let Ok(g) = u8::from_str_radix(g, 16) else {
            return Err(ParseColorError);
        };

        let Ok(b) = u8::from_str_radix(b, 16) else {
            return Err(ParseColorError);
        };

        let Ok(a) = u8::from_str_radix(a, 16) else {
            return Err(ParseColorError);
        };

        Ok(Self(
            (r as u32) | (g as u32) << 8 | (b as u32) << 16 | (a as u32) << 24,
        ))
    }
}

impl IntoPropValue<VNode> for Color {
    #[inline]
    fn into_prop_value(self) -> VNode {
        self.0.to_string().into()
    }
}

struct HexColor(Color);

impl fmt::Display for HexColor {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let r = self.0.red();
        let g = self.0.green();
        let b = self.0.blue();
        let a = self.0.alpha();

        if a != 0xff {
            write!(f, "#{r:02x}{g:02x}{b:02x}{a:02x}")
        } else {
            write!(f, "#{r:02x}{g:02x}{b:02x}")
        }
    }
}

impl fmt::Debug for HexColor {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl fmt::Display for Color {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        HexColor(*self).fmt(f)
    }
}

impl fmt::Debug for Color {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Color").field(&HexColor(*self)).finish()
    }
}

impl Encode<Binary> for Color {
    type Encode = Self;

    const IS_BITWISE_ENCODE: bool = true;

    #[inline]
    fn encode<E>(&self, encoder: E) -> Result<(), E::Error>
    where
        E: Encoder<Mode = Binary>,
    {
        self.0.encode(encoder)
    }

    #[inline]
    fn as_encode(&self) -> &Self::Encode {
        self
    }
}

impl Encode<Text> for Color {
    type Encode = Self;

    const IS_BITWISE_ENCODE: bool = false;

    #[inline]
    fn encode<E>(&self, encoder: E) -> Result<(), E::Error>
    where
        E: Encoder<Mode = Text>,
    {
        encoder.collect_string(self)
    }

    #[inline]
    fn as_encode(&self) -> &Self::Encode {
        self
    }
}

impl<'de, A> Decode<'de, Binary, A> for Color
where
    A: Allocator,
{
    const IS_BITWISE_DECODE: bool = false;

    #[inline]
    fn decode<D>(decoder: D) -> Result<Self, D::Error>
    where
        D: Decoder<'de>,
    {
        Ok(Color(u32::decode(decoder)?))
    }
}

impl<'de, A> Decode<'de, Text, A> for Color
where
    A: Allocator,
{
    const IS_BITWISE_DECODE: bool = false;

    #[inline]
    fn decode<D>(decoder: D) -> Result<Self, D::Error>
    where
        D: Decoder<'de>,
    {
        let cx = decoder.cx();

        decoder.decode_unsized(|string: &str| {
            let color = string.parse().map_err(|error| cx.custom(error))?;
            Ok(color)
        })
    }
}

/// Empty response after a volume change has been processed.
#[derive(Debug, Encode, Decode)]
pub struct Empty;

/// Set the state of a control target.
#[derive(Debug, Encode, Decode)]
pub struct UpdateStateRequest {
    /// The target to update the state for.
    pub target: ControlTarget,
    /// The gain to set.
    pub gain: f32,
    /// The mute state to set.
    pub mute: bool,
    /// The solo state to set.
    pub solo: bool,
}

impl UpdateStateRequest {
    /// Create an empty update link request.
    #[inline]
    pub fn empty(target: ControlTarget) -> Self {
        Self {
            target,
            gain: 1.0,
            mute: false,
            solo: false,
        }
    }
}

/// Empty response after a volume change has been processed.
#[derive(Debug, Encode, Decode)]
pub struct SetSoloResponse;

/// Port state update event.
#[derive(Debug, Encode, Decode)]
pub struct PortUpdatedEvent {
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
    /// The color the port has.
    pub color: Color,
    /// The gain to set.
    pub gain: f32,
    /// Whether the port is muted.
    pub mute: bool,
    /// Whether the port is soloed.
    pub solo: bool,
}

/// Bus port state update.
#[derive(Debug, Encode, Decode)]
pub struct LinkUpdatedEvent {
    /// The bus the port is associated with.
    pub bus_id: BusUuid,
    /// The link that is being modified.
    pub link: Link,
    /// Whether the link is enabled in the browser.
    pub enabled: bool,
    /// The gain to set.
    pub gain: f32,
    /// Whether the port is muted.
    pub mute: bool,
    /// Whether the port is soloed.
    pub solo: bool,
}

/// Remove a port.
#[derive(Debug, Encode, Decode)]
pub struct PortRemovedEvent {
    /// The identifier of the port.
    pub port_id: PortUuid,
}

/// Update a bus.
#[derive(Debug, Encode, Decode)]
pub struct BusUpdatedEvent {
    /// The bus being updated.
    pub bus_id: BusUuid,
    /// The order of the bus.
    pub order: u32,
    /// The name of the updated bus.
    pub name: String,
    /// The gain of the bus.
    pub gain: f32,
}

/// Remove a bus.
#[derive(Debug, Encode, Decode)]
pub struct BusRemovedEvent {
    /// The bus being updated.
    pub bus_id: BusUuid,
}

/// Update the order of a collection of ports.
#[derive(Debug, Encode, Decode)]
pub struct PortsOrderedEvent {
    /// Port orders to update.
    pub orders: Vec<(PortUuid, u32)>,
}

/// Update the order of a collection of buses.
#[derive(Debug, Encode, Decode)]
pub struct BusesOrderedEvent {
    /// Bus orders to update.
    pub orders: Vec<(BusUuid, u32)>,
}

/// An event emitted to provide diagnostics to the connected client about the
/// state of the DSP by how long it takes to process audio samples.
#[derive(Debug, Encode, Decode)]
pub struct TimingsEvent {
    /// The sum of samples.
    pub sum: u64,
    /// The number of samples.
    pub count: u64,
    /// The minimum timing.
    pub min: u64,
    /// The maximum timing.
    pub max: u64,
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
    /// Color to add port with.
    pub color: Color,
}

/// Remove a port.
#[derive(Debug, Encode, Decode)]
pub struct RemovePortRequest {
    /// The direction of the port to add.
    pub direction: Direction,
    /// The port to remove.
    pub port_id: PortUuid,
}

/// Rename a port.
#[derive(Debug, Encode, Decode)]
pub struct UpdatePortRequest<'de> {
    /// The port to rename.
    pub port_id: PortUuid,
    /// Name to set.
    pub name: &'de str,
    /// Channel to set.
    pub channel: Channel,
    /// Color to update port with.
    pub color: Color,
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

/// Add a new port.
#[derive(Debug, Encode, Decode)]
pub struct AddBusRequest<'de> {
    /// The name of the bus to add.
    pub name: &'de str,
}

/// Remove a bus.
#[derive(Debug, Encode, Decode)]
pub struct RemoveBusRequest {
    /// The bus to remove.
    pub bus_id: BusUuid,
}

/// Rename a bus.
#[derive(Debug, Encode, Decode)]
pub struct UpdateBusRequest<'de> {
    /// The bus to rename.
    pub bus_id: BusUuid,
    /// Name to set.
    pub name: &'de str,
}

/// Remove a bus.
#[derive(Debug, Encode, Decode)]
pub struct ReorderBusRequest {
    /// The bus to remove.
    pub bus_id: BusUuid,
    /// Where to move the bus.
    pub delta: i32,
}

/// Remove a link.
#[derive(Debug, Encode, Decode)]
pub struct EnableLinkRequest {
    /// The bus the link belongs to.
    pub bus_id: BusUuid,
    /// The link to enable or disable.
    pub link: Link,
    /// Whether the link is enabled or not.
    pub enabled: bool,
}

/// A link has been removed.
#[derive(Debug, Encode, Decode)]
pub struct LinkRemovedEvent {
    pub bus_id: BusUuid,
    pub link: Link,
}

/// Create a new control group.
#[derive(Debug, Encode, Decode)]
pub struct CreateControlGroupRequest {
    /// The target to include in the new control group.
    pub target: ControlTarget,
}

/// Control group action.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, Hash)]
#[musli(Text)]
pub enum ControlGroupAction {
    #[musli(Text, name = "assign")]
    Assign,
    #[musli(Text, name = "unassign")]
    Unassign,
}

/// Update control group membership.
#[derive(Debug, Encode, Decode)]
pub struct UpdateControlGroupRequest {
    /// The target to modify.
    pub target: ControlTarget,
    /// The control group to assign or unassign.
    pub group_id: ControlGroupUuid,
    /// The action to perform.
    pub action: ControlGroupAction,
}

/// Remove control group or unassign target from all groups.
#[derive(Debug, Encode, Decode)]
pub struct RemoveControlGroupRequest {
    /// The target to remove from all control groups.
    pub target: ControlTarget,
}

/// Control group created event.
#[derive(Debug, Encode, Decode)]
pub struct ControlGroupCreatedEvent {
    /// The control group ID.
    pub group_id: ControlGroupUuid,
    /// The target that created the group.
    pub target: ControlTarget,
}

/// Control group updated event.
#[derive(Debug, Encode, Decode)]
pub struct ControlGroupUpdatedEvent {
    /// The control group ID.
    pub group_id: ControlGroupUuid,
    /// The target that was assigned or unassigned.
    pub target: ControlTarget,
    /// The action that was performed.
    pub action: ControlGroupAction,
}

/// Control group removed event.
#[derive(Debug, Encode, Decode)]
pub struct ControlTargetRemovedEvent {
    /// The target that was removed from all groups.
    pub target: ControlTarget,
}

/// Message sent when initialy connecting to the server, sending over the state
/// to the client.
#[derive(Debug, Encode, Decode)]
pub enum Event {
    /// The client is connected.
    Connected,
    /// A client is fully configured.
    Started,
    /// A streamed port state update.
    PortUpdated(PortUpdatedEvent),
    /// A port has been removed.
    PortRemoved(PortRemovedEvent),
    /// A bus has been updated.
    BusUpdated(BusUpdatedEvent),
    /// A bus has been removed.
    BusRemoved(BusRemovedEvent),
    /// A streamed bus port state update.
    LinkUpdated(LinkUpdatedEvent),
    /// Update ports order.
    PortsOrdered(PortsOrderedEvent),
    /// Update buses order.
    BusesOrdered(BusesOrderedEvent),
    /// Control group created.
    ControlGroupCreated(ControlGroupCreatedEvent),
    /// Control group updated.
    ControlGroupUpdated(ControlGroupUpdatedEvent),
    /// Control group removed.
    ControlTargetRemoved(ControlTargetRemovedEvent),
    /// Received DSP timings.
    TimingsUpdated(TimingsEvent),
}

impl Event {
    pub fn kind(&self) -> &'static str {
        match self {
            Event::Connected => "connected",
            Event::Started => "started",
            Event::PortUpdated(_) => "port-updated",
            Event::PortRemoved(_) => "port-removed",
            Event::BusUpdated(_) => "bus-updated",
            Event::BusRemoved(_) => "bus-removed",
            Event::LinkUpdated(_) => "link-updated",
            Event::PortsOrdered(_) => "ports-ordered",
            Event::BusesOrdered(_) => "buses-ordered",
            Event::ControlGroupCreated(_) => "control-group-created",
            Event::ControlGroupUpdated(_) => "control-group-updated",
            Event::ControlTargetRemoved(_) => "control-target-removed",
            Event::TimingsUpdated(_) => "timings-updated",
        }
    }
}

/// Output samples send.
#[derive(Debug, Encode, Decode)]
pub struct SamplesBody {
    /// Samples collected.
    pub samples: Vec<(SampleTarget, f32)>,
}
