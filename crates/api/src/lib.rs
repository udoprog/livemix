use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use musli::mode::{Binary, Text};
use musli::{Allocator, Context, Decode, Decoder, Encode, Encoder};
use musli_web::api;
#[cfg(feature = "yew")]
use yew::html::IntoPropValue;
#[cfg(feature = "yew")]
use yew::virtual_dom::{Key, VNode};

mod language;
pub use self::language::{Language, ParseLanguageErr};

mod country;
pub use self::country::{Country, ParseCountryErr};

mod locale;
pub use self::locale::{Locale, ParseLocaleErr};

api::define! {
    pub type UpdateState;
    impl Endpoint for UpdateState {
        impl Request for UpdateStateRequest;
        type Response<'de> = Empty;
    }

    pub type AddPort;
    impl Endpoint for AddPort {
        impl<'de> Request for AddPortRequest<'de>;
        type Response<'de> = Empty;
    }

    pub type UpdatePort;
    impl Endpoint for UpdatePort {
        impl<'de> Request for UpdatePortRequest<'de>;
        type Response<'de> = Empty;
    }

    pub type RemovePort;
    impl Endpoint for RemovePort {
        impl Request for RemovePortRequest;
        type Response<'de> = Empty;
    }

    pub type ReorderPort;
    impl Endpoint for ReorderPort {
        impl Request for ReorderPortRequest;
        type Response<'de> = Empty;
    }

    pub type AddBus;
    impl Endpoint for AddBus {
        impl<'de> Request for AddBusRequest<'de>;
        type Response<'de> = Empty;
    }

    pub type UpdateBus;
    impl Endpoint for UpdateBus {
        impl<'de> Request for UpdateBusRequest<'de>;
        type Response<'de> = Empty;
    }

    pub type RemoveBus;
    impl Endpoint for RemoveBus {
        impl Request for RemoveBusRequest;
        type Response<'de> = Empty;
    }

    pub type ReorderBus;
    impl Endpoint for ReorderBus {
        impl Request for ReorderBusRequest;
        type Response<'de> = Empty;
    }

    pub type EnableLink;
    impl Endpoint for EnableLink {
        impl Request for EnableLinkRequest;
        type Response<'de> = Empty;
    }

    pub type SetPortAnalyze;
    impl Endpoint for SetPortAnalyze {
        impl Request for SetPortAnalyzeRequest;
        type Response<'de> = Empty;
    }

    pub type SetBusAnalyze;
    impl Endpoint for SetBusAnalyze {
        impl Request for SetBusAnalyzeRequest;
        type Response<'de> = Empty;
    }

    pub type SetPortMeter;
    impl Endpoint for SetPortMeter {
        impl Request for SetPortMeterRequest;
        type Response<'de> = Empty;
    }

    pub type SetLinkMeter;
    impl Endpoint for SetLinkMeter {
        impl Request for SetLinkMeterRequest;
        type Response<'de> = Empty;
    }

    pub type SetLinkInsertion;
    impl Endpoint for SetLinkInsertion {
        impl Request for SetLinkInsertionRequest;
        type Response<'de> = Empty;
    }

    pub type AddGraphLink;
    impl Endpoint for AddGraphLink {
        impl<'de> Request for AddGraphLinkRequest<'de>;
        type Response<'de> = Empty;
    }

    pub type RemoveGraphLink;
    impl Endpoint for RemoveGraphLink {
        impl Request for RemoveGraphLinkRequest;
        type Response<'de> = Empty;
    }

    pub type SetGraphLinkEnabled;
    impl Endpoint for SetGraphLinkEnabled {
        impl Request for SetGraphLinkEnabledRequest;
        type Response<'de> = Empty;
    }

    pub type CreateControlGroup;
    impl Endpoint for CreateControlGroup {
        impl Request for CreateControlGroupRequest;
        type Response<'de> = Empty;
    }

    pub type UpdateControlGroup;
    impl Endpoint for UpdateControlGroup {
        impl Request for UpdateControlGroupRequest;
        type Response<'de> = Empty;
    }

    pub type RemoveControlGroup;
    impl Endpoint for RemoveControlGroup {
        impl Request for RemoveControlGroupRequest;
        type Response<'de> = Empty;
    }

    pub type State;
    impl Broadcast for State {
        impl Event for StateEvent;
    }

    pub type Samples;
    impl Broadcast for Samples {
        impl Event for SamplesBody;
    }

    pub type Spectra;
    impl Broadcast for Spectra {
        impl Event for SpectraBody;
    }
}

macro_rules! id {
    (
        $(
            $(#[doc = $doc:literal])*
            $vis:vis struct $name:ident;
        )*
    ) => {
        $(
            $(#[doc = $doc])*
            ///
            /// Identifiers are opaque 64-bit numbers, stored directly as
            /// integers in the database and displayed as URL-safe base64.
            #[derive(Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
            #[repr(transparent)]
            #[musli(transparent)]
            $vis struct $name(u64);

            impl $name {
                /// An empty identifier.
                $vis const EMPTY: Self = Self(0);

                /// Construct a new identifier from a raw `u64`.
                #[inline]
                $vis const fn new(id: u64) -> Self {
                    Self(id)
                }

                /// Get the raw `u64` representation of the identifier.
                #[inline]
                $vis const fn get(self) -> u64 {
                    self.0
                }

                /// Test if this is the empty identifier.
                #[inline]
                $vis const fn is_empty(&self) -> bool {
                    self.0 == 0
                }

                /// Construct a new random identifier.
                #[cfg(feature = "rand")]
                #[inline]
                $vis fn random() -> Self {
                    Self(::rand::random())
                }
            }

            impl fmt::Display for $name {
                #[inline]
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    let bytes = self.0.to_be_bytes();

                    let d = ::base64::display::Base64Display::new(
                        &bytes,
                        &::base64::engine::general_purpose::URL_SAFE_NO_PAD,
                    );

                    d.fmt(f)
                }
            }

            impl fmt::Debug for $name {
                #[inline]
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    fmt::Display::fmt(self, f)
                }
            }

            impl FromStr for $name {
                type Err = ::base64::DecodeSliceError;

                #[inline]
                fn from_str(s: &str) -> Result<Self, Self::Err> {
                    use ::base64::Engine as _;
                    let mut bytes = [0u8; 8];

                    ::base64::engine::general_purpose::URL_SAFE_NO_PAD
                        .decode_slice(s.as_bytes(), &mut bytes)?;

                    Ok(Self(u64::from_be_bytes(bytes)))
                }
            }

            #[cfg(feature = "yew")]
            impl IntoPropValue<VNode> for $name {
                #[inline]
                fn into_prop_value(self) -> VNode {
                    self.to_string().into()
                }
            }

            #[cfg(feature = "yew")]
            impl From<$name> for Key {
                #[inline]
                fn from(id: $name) -> Self {
                    Key::from(id.0 as u128)
                }
            }

            #[cfg(feature = "sqll")]
            impl ::sqll::FromColumn<'_> for $name {
                type Type = ::sqll::ty::Integer;

                #[inline]
                fn from_column(
                    stmt: &::sqll::Statement,
                    index: ::sqll::ty::Integer,
                ) -> ::sqll::Result<Self> {
                    let value = i64::from_column(stmt, index)?;
                    Ok(Self(value.cast_unsigned()))
                }
            }

            #[cfg(feature = "sqll")]
            impl ::sqll::BindValue for $name {
                #[inline]
                fn bind_value(
                    &self,
                    stmt: &mut ::sqll::Statement,
                    index: ::sqll::Index,
                ) -> ::sqll::Result<()> {
                    self.0.cast_signed().bind_value(stmt, index)
                }
            }
        )*
    };
}

id! {
    /// The global identifier of a port.
    pub struct PortId;
    /// The global identifier of a bus.
    pub struct BusId;
    /// Control group.
    pub struct ControlGroupId;
    /// A persistent link between a livemix port and an external PipeWire port.
    pub struct GraphLinkId;
}

/// The target of a control group.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type")]
pub enum ControlTarget {
    #[musli(Text, name = "port")]
    Port { id: PortId },
    #[musli(Text, name = "bus-link")]
    BusLink { id: BusId, link: Link },
}

/// The target of a sample.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type")]
pub enum SampleTarget {
    #[musli(Text, name = "port")]
    Port { id: PortId },
    #[musli(Text, name = "bus-link")]
    BusLink { id: BusId, link: Link },
}

/// A link.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Binary, packed)]
pub struct Link {
    /// The input port the link is from.
    pub from: PortId,
    /// The output port the link is to.
    pub to: PortId,
}

impl Link {
    /// Construct a new link.
    #[inline]
    pub fn new(from: PortId, to: PortId) -> Self {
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

/// Where a meter taps its signal, or where a bus route injects, relative to the
/// fader.
///
/// Serialized to the database as an integer via [`sqll::ty::Integer`]: the
/// `Unknown` sentinel is encoded as `0`, `PreFader` as `1` and `PostFader` as
/// `2`. Both `Unknown` and `PostFader` behave as post-fader at runtime (see
/// [`Insertion::is_post_fader`]), so a defaulted or unrecognized value falls
/// back to the safe post-fader default.
#[derive(Default, Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Insertion {
    /// Unknown/unspecified; encoded as `0` and treated as post-fader.
    #[musli(Text, name = "unknown")]
    Unknown,
    /// Tap or inject the signal before the fader.
    #[musli(Text, name = "pre")]
    PreFader,
    /// Tap or inject the signal after the fader.
    #[default]
    #[musli(Text, name = "post")]
    PostFader,
}

impl Insertion {
    /// Whether this insertion point is post-fader.
    ///
    /// Both `PostFader` and the `Unknown` sentinel count as post-fader, matching
    /// the default behavior applied to existing rows.
    #[inline]
    pub fn is_post_fader(self) -> bool {
        !matches!(self, Insertion::PreFader)
    }

    /// A short, stable string for the insertion point.
    #[inline]
    pub fn short(self) -> &'static str {
        match self {
            Insertion::Unknown => "unknown",
            Insertion::PreFader => "pre",
            Insertion::PostFader => "post",
        }
    }
}

impl FromStr for Insertion {
    type Err = ();

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pre" => Ok(Insertion::PreFader),
            "post" => Ok(Insertion::PostFader),
            "unknown" => Ok(Insertion::Unknown),
            _ => Err(()),
        }
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::FromColumn<'_> for Insertion {
    type Type = ::sqll::ty::Integer;

    #[inline]
    fn from_column(stmt: &::sqll::Statement, index: ::sqll::ty::Integer) -> ::sqll::Result<Self> {
        let value = i64::from_column(stmt, index)?;

        Ok(match value {
            1 => Insertion::PreFader,
            2 => Insertion::PostFader,
            // Unknown, and any future/corrupt discriminant, decodes to the
            // post-fader-behaving sentinel rather than failing the load.
            _ => Insertion::Unknown,
        })
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::BindValue for Insertion {
    #[inline]
    fn bind_value(&self, stmt: &mut ::sqll::Statement, index: ::sqll::Index) -> ::sqll::Result<()> {
        let value: i64 = match self {
            Insertion::Unknown => 0,
            Insertion::PreFader => 1,
            Insertion::PostFader => 2,
        };

        value.bind_value(stmt, index)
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

        impl FromStr for $name {
            type Err = InvalidChannelError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                if let Some(rest) = s.strip_prefix("AUX") {
                    let value = rest.parse::<u32>().map_err(|_| InvalidChannelError)?;
                    let value = <$aux_ty>::new(value).ok_or(InvalidChannelError)?;
                    return Ok(Self::$aux(value));
                }

                match s {
                    $($variant_prop => Ok(Self::$variant),)*
                    _ => Err(InvalidChannelError),
                }
            }
        }
    }
}

/// Error raised when a channel cannot be parsed from its property string.
#[derive(Debug)]
#[non_exhaustive]
pub struct InvalidChannelError;

impl fmt::Display for InvalidChannelError {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Invalid channel")
    }
}

impl core::error::Error for InvalidChannelError {}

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

#[cfg(feature = "yew")]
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
    pub port_id: PortId,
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
    /// Whether frequency-domain (spectrum) analysis is enabled for the port.
    pub analyze: bool,
    /// Where the port's meter (and analyzer) taps its signal.
    pub meter: Insertion,
}

/// Bus port state update.
#[derive(Debug, Encode, Decode)]
pub struct LinkUpdatedEvent {
    /// The bus the port is associated with.
    pub bus_id: BusId,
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
    /// Where the link's meter (and analyzer) taps its signal.
    pub meter: Insertion,
    /// Where this route injects the source signal, relative to the source fader.
    pub insertion: Insertion,
}

/// Remove a port.
#[derive(Debug, Encode, Decode)]
pub struct PortRemovedEvent {
    /// The identifier of the port.
    pub port_id: PortId,
}

/// Update a bus.
#[derive(Debug, Encode, Decode)]
pub struct BusUpdatedEvent {
    /// The bus being updated.
    pub bus_id: BusId,
    /// The order of the bus.
    pub order: u32,
    /// The name of the updated bus.
    pub name: String,
    /// The gain of the bus.
    pub gain: f32,
    /// Whether frequency-domain (spectrum) analysis is enabled for the bus's
    /// links.
    pub analyze: bool,
}

/// Remove a bus.
#[derive(Debug, Encode, Decode)]
pub struct BusRemovedEvent {
    /// The bus being updated.
    pub bus_id: BusId,
}

/// Update the order of a collection of ports.
#[derive(Debug, Encode, Decode)]
pub struct PortsOrderedEvent {
    /// Port orders to update.
    pub orders: Vec<(PortId, u32)>,
}

/// Update the order of a collection of buses.
#[derive(Debug, Encode, Decode)]
pub struct BusesOrderedEvent {
    /// Bus orders to update.
    pub orders: Vec<(BusId, u32)>,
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
    /// DSP health counters over the last ~1s window. Any non-zero value is an
    /// audible glitch; see the individual fields.
    pub health: HealthEvent,
}

/// Cumulative DSP health counters, surfaced alongside the timings.
#[derive(Debug, Default, Encode, Decode)]
pub struct HealthEvent {
    /// A connected input mix had no data ready when the cycle ran, so it
    /// contributed silence.
    pub input_xruns: u64,
    /// An output port had no free buffer when the cycle ran, so it produced
    /// nothing at all.
    pub output_xruns: u64,
    /// An input mix delivered a block that was not exactly one cycle long.
    pub input_size_mismatch: u64,
    /// An acquired output buffer was too small to hold a whole cycle.
    pub output_size_mismatch: u64,
    /// A downstream peer had not consumed the block it was handed last time
    /// before the next one overwrote it, so a whole cycle was dropped unread.
    pub output_stalled: u64,
    /// An output port took no part in the cycle because its format was not
    /// negotiated or it had no buffers yet, so its peers saw a stale block.
    pub output_inactive: u64,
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
    pub port_id: PortId,
}

/// Rename a port.
#[derive(Debug, Encode, Decode)]
pub struct UpdatePortRequest<'de> {
    /// The port to rename.
    pub port_id: PortId,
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
    pub port_id: PortId,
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
    pub bus_id: BusId,
}

/// Rename a bus.
#[derive(Debug, Encode, Decode)]
pub struct UpdateBusRequest<'de> {
    /// The bus to rename.
    pub bus_id: BusId,
    /// Name to set.
    pub name: &'de str,
}

/// Remove a bus.
#[derive(Debug, Encode, Decode)]
pub struct ReorderBusRequest {
    /// The bus to remove.
    pub bus_id: BusId,
    /// Where to move the bus.
    pub delta: i32,
}

/// Remove a link.
#[derive(Debug, Encode, Decode)]
pub struct EnableLinkRequest {
    /// The bus the link belongs to.
    pub bus_id: BusId,
    /// The link to enable or disable.
    pub link: Link,
    /// Whether the link is enabled or not.
    pub enabled: bool,
}

/// Enable or disable spectrum analysis for a port.
#[derive(Debug, Encode, Decode)]
pub struct SetPortAnalyzeRequest {
    /// The port to update.
    pub port_id: PortId,
    /// Whether spectrum analysis should be enabled.
    pub analyze: bool,
}

/// Enable or disable spectrum analysis for a bus (all of its links).
#[derive(Debug, Encode, Decode)]
pub struct SetBusAnalyzeRequest {
    /// The bus to update.
    pub bus_id: BusId,
    /// Whether spectrum analysis should be enabled.
    pub analyze: bool,
}

/// Set the pre/post-fader tap point for a port's meter (and its analyzer).
#[derive(Debug, Encode, Decode)]
pub struct SetPortMeterRequest {
    /// The port to update.
    pub port_id: PortId,
    /// Where the port meter (and spectrum) taps its signal.
    pub meter: Insertion,
}

/// Set the pre/post-fader tap point for a bus link's meter (and its analyzer).
#[derive(Debug, Encode, Decode)]
pub struct SetLinkMeterRequest {
    /// The bus the link belongs to.
    pub bus_id: BusId,
    /// The link to update.
    pub link: Link,
    /// Where the link meter (and spectrum) taps its signal.
    pub meter: Insertion,
}

/// Set the pre/post-fader injection point for a bus route.
#[derive(Debug, Encode, Decode)]
pub struct SetLinkInsertionRequest {
    /// The bus the link belongs to.
    pub bus_id: BusId,
    /// The link to update.
    pub link: Link,
    /// Where the route injects its signal into the destination.
    pub insertion: Insertion,
}

/// A link has been removed.
#[derive(Debug, Encode, Decode)]
pub struct LinkRemovedEvent {
    pub bus_id: BusId,
    pub link: Link,
}

/// Add a persistent link between a livemix port and an external PipeWire port.
#[derive(Debug, Encode, Decode)]
pub struct AddGraphLinkRequest<'de> {
    /// The livemix port to link.
    pub port: PortId,
    /// The `node.name` of the external endpoint.
    pub node_name: &'de str,
    /// The `port.name` of the external endpoint.
    pub port_name: &'de str,
    /// The `object.path` of the external endpoint, for diagnostics/labels.
    pub object_path: Option<&'de str>,
}

/// Remove a persistent graph link.
#[derive(Debug, Encode, Decode)]
pub struct RemoveGraphLinkRequest {
    /// The graph link to remove.
    pub id: GraphLinkId,
}

/// Enable or disable a persistent graph link.
#[derive(Debug, Encode, Decode)]
pub struct SetGraphLinkEnabledRequest {
    /// The graph link to update.
    pub id: GraphLinkId,
    /// Whether the link should be active.
    pub enabled: bool,
}

/// A graph link has been added or updated.
#[derive(Debug, Encode, Decode)]
pub struct GraphLinkUpdatedEvent {
    /// The graph link identifier.
    pub id: GraphLinkId,
    /// The livemix port this link is attached to.
    pub port: PortId,
    /// The direction of the livemix port.
    pub direction: Direction,
    /// The `node.name` of the external endpoint.
    pub node_name: String,
    /// The `port.name` of the external endpoint.
    pub port_name: String,
    /// The `object.path` of the external endpoint, if known.
    pub object_path: Option<String>,
    /// Whether the link is active.
    pub enabled: bool,
}

/// A graph link has been removed.
#[derive(Debug, Encode, Decode)]
pub struct GraphLinkRemovedEvent {
    /// The graph link identifier.
    pub id: GraphLinkId,
}

/// A live PipeWire link the backend has created for a graph link. Because
/// `node.name` is not unique, one graph link may produce several of these.
#[derive(Debug, Encode, Decode, Clone)]
pub struct RuntimeLink {
    /// The persistent graph link this connection fulfills.
    pub graph_link: GraphLinkId,
    /// Global id of the external node this connects to (unique this session).
    pub node_id: u32,
    /// A friendlier display name for that node, if available.
    pub node_label: Option<String>,
    /// Whether the link is bound and active (vs. pending).
    pub active: bool,
}

/// The full set of live links the backend currently maintains.
#[derive(Debug, Encode, Decode)]
pub struct RuntimeLinksEvent {
    /// Every live link, across all graph links.
    pub links: Vec<RuntimeLink>,
}

/// An external PipeWire port has appeared or disappeared in the graph.
#[derive(Debug, Encode, Decode)]
pub struct ExternalPortEvent {
    /// The `node.name` of the external port. Identity used for links.
    pub node_name: String,
    /// A friendlier `node.description` for display only, if available.
    pub node_label: Option<String>,
    /// The `port.name` of the external port.
    pub port_name: String,
    /// The direction of the external port.
    pub direction: Direction,
    /// The `object.path` of the external port, if known.
    pub object_path: Option<String>,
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
    pub group_id: ControlGroupId,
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
    pub group_id: ControlGroupId,
    /// The target that created the group.
    pub target: ControlTarget,
}

/// Control group updated event.
#[derive(Debug, Encode, Decode)]
pub struct ControlGroupUpdatedEvent {
    /// The control group ID.
    pub group_id: ControlGroupId,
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
pub enum StateEvent {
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
    /// A graph link has been added or updated.
    GraphLinkUpdated(GraphLinkUpdatedEvent),
    /// A graph link has been removed.
    GraphLinkRemoved(GraphLinkRemovedEvent),
    /// An external port appeared in the PipeWire graph.
    ExternalPortDiscovered(ExternalPortEvent),
    /// An external port disappeared from the PipeWire graph.
    ExternalPortRemoved(ExternalPortEvent),
    /// The set of live links the backend maintains has changed.
    RuntimeLinksUpdated(RuntimeLinksEvent),
}

impl StateEvent {
    pub fn kind(&self) -> &'static str {
        match self {
            StateEvent::Connected => "connected",
            StateEvent::Started => "started",
            StateEvent::PortUpdated(_) => "port-updated",
            StateEvent::PortRemoved(_) => "port-removed",
            StateEvent::BusUpdated(_) => "bus-updated",
            StateEvent::BusRemoved(_) => "bus-removed",
            StateEvent::LinkUpdated(_) => "link-updated",
            StateEvent::PortsOrdered(_) => "ports-ordered",
            StateEvent::BusesOrdered(_) => "buses-ordered",
            StateEvent::ControlGroupCreated(_) => "control-group-created",
            StateEvent::ControlGroupUpdated(_) => "control-group-updated",
            StateEvent::ControlTargetRemoved(_) => "control-target-removed",
            StateEvent::TimingsUpdated(_) => "timings-updated",
            StateEvent::GraphLinkUpdated(_) => "graph-link-updated",
            StateEvent::GraphLinkRemoved(_) => "graph-link-removed",
            StateEvent::ExternalPortDiscovered(_) => "external-port-discovered",
            StateEvent::ExternalPortRemoved(_) => "external-port-removed",
            StateEvent::RuntimeLinksUpdated(_) => "runtime-links-updated",
        }
    }
}

/// Output samples send.
#[derive(Debug, Encode, Decode)]
pub struct SamplesBody {
    /// Samples collected.
    pub samples: Vec<(SampleTarget, f32)>,
}

/// A frame of frequency-domain (spectrum) magnitudes for the targets that have
/// analysis enabled.
///
/// Each entry pairs a target with its per-bin magnitudes, from DC up to (but not
/// including) the Nyquist frequency. The number of bins is fixed by the audio
/// engine's FFT size; the client scales each bin for display. `sample_rate`
/// gives the graph's sample rate in Hz so the client can label each bin's
/// frequency (`freq(k) = k * sample_rate / (2 * bins.len())`).
#[derive(Debug, Encode, Decode)]
pub struct SpectraBody {
    /// The graph's negotiated sample rate in Hz, or `0` if not yet known.
    pub sample_rate: u32,
    /// The spectra collected this frame, one entry per analyzed target.
    pub spectra: Vec<(SampleTarget, Vec<f32>)>,
}
