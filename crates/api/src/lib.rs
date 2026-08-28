use core::any::TypeId;
use std::borrow::Cow;
use std::fmt;
use std::mem;
use std::str::FromStr;

#[cfg(feature = "yew")]
use implicit_clone::unsync::IString;
use musli::mode::{Binary, Text};
use musli::{Allocator, Context, Decode, Decoder, Encode, Encoder};
use musli_web::api;
#[cfg(feature = "yew")]
use yew::html::IntoPropValue;
#[cfg(feature = "yew")]
use yew::virtual_dom::{Key, VNode};

mod config_field;
pub use self::config_field::{
    ConfigField, UnknownConfigField, dock_key, dock_of, graph_link_key, graph_link_of, mix_key,
    mix_of, surface_key, surface_of, window_key, window_of,
};

mod config_key;
pub use self::config_key::{
    ConfigKey, ConfigKeyErrorKind, ConfigSegment, MAX_SEGMENTS, ParseConfigKeyError,
};

mod stored;
pub use self::stored::is_default;

mod graph_config;
pub use self::graph_config::GraphConfig;

mod device_periods;
pub use self::device_periods::DevicePeriods;

mod server_config;
pub use self::server_config::{Bind, ParseBindError, ServerConfig};

mod solo_config;
pub use self::solo_config::{SoloConfig, SoloMode, SoloRouting};

mod tracks_config;
pub use self::tracks_config::{Tempo, TracksConfig, ZoomFocus};

mod tutorial_config;
pub use self::tutorial_config::{ParseVersionError, TutorialConfig, Version};

mod transport;
pub use self::transport::{TransportCommand, TransportState};

mod language;
pub use self::language::{Language, ParseLanguageErr};

mod country;
pub use self::country::{Country, ParseCountryErr};

mod locale;
pub use self::locale::{Locale, ParseLocaleErr};

mod rule;
pub use self::rule::{
    InvalidPattern, ParseRuleError, Pattern, Properties, Rule, RuleErrorKind, Span, Union,
};

mod audio_backend_kind;
pub use self::audio_backend_kind::{
    AudioBackendKind, AudioBackendStatus, Availability, BackendCapabilities, QuantumControl,
    UnknownAudioBackend,
};

pub mod graph;
pub use self::graph::{GlobalId, GraphNode, GraphPort, Periods, Props, Role};

pub mod fader;

mod control;
pub use self::control::{
    ControlAddress, ControlStrip, GlobalControl, ParseControlError, StripControl,
};

pub mod mcu;
pub use self::mcu::{McuControl, McuKind};

pub mod midi_binding;
pub use self::midi_binding::{Grip, MidiMode, Takeover};

mod controller;
pub use self::controller::{Controller, MidiProtocol};

mod midi_mapping;
pub use self::midi_mapping::{MidiMapping, Trigger};

mod midi_message;
pub use self::midi_message::{BEND_CENTRE, MidiControl, MidiControlKind, MidiMessage};

mod subscription;
pub use self::subscription::Subscription;

mod peer_config;
#[cfg(feature = "rand")]
pub use self::peer_config::generate_key;
pub use self::peer_config::{KEY_BYTES, PeerConfig};

mod peer;
pub use self::peer::Peer;

api::define! {
    pub type UpdateState;
    impl Endpoint for UpdateState {
        impl Request for UpdateStateRequest;
        type Response<'de> = Empty;
    }

    pub type AddPort;
    impl Endpoint for AddPort {
        impl Request for AddPortRequest;
        type Response<'de> = Empty;
    }

    pub type SetPortConfig;
    impl Endpoint for SetPortConfig {
        impl Request for SetPortConfigRequest;
        type Response<'de> = Empty;
    }

    pub type SetPortKind;
    impl Endpoint for SetPortKind {
        impl Request for SetPortKindRequest;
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
        impl Request for AddBusRequest;
        type Response<'de> = Empty;
    }

    pub type SetBusConfig;
    impl Endpoint for SetBusConfig {
        impl Request for SetBusConfigRequest;
        type Response<'de> = Empty;
    }

    pub type SetBusKind;
    impl Endpoint for SetBusKind {
        impl Request for SetBusKindRequest;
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

    pub type AddDca;
    impl Endpoint for AddDca {
        impl Request for AddDcaRequest;
        type Response<'de> = Empty;
    }

    pub type SetDcaConfig;
    impl Endpoint for SetDcaConfig {
        impl Request for SetDcaConfigRequest;
        type Response<'de> = Empty;
    }

    pub type RemoveDca;
    impl Endpoint for RemoveDca {
        impl Request for RemoveDcaRequest;
        type Response<'de> = Empty;
    }

    pub type ReorderDca;
    impl Endpoint for ReorderDca {
        impl Request for ReorderDcaRequest;
        type Response<'de> = Empty;
    }

    pub type AssignDca;
    impl Endpoint for AssignDca {
        impl Request for AssignDcaRequest;
        type Response<'de> = Empty;
    }

    pub type SetPortMonitor;
    impl Endpoint for SetPortMonitor {
        impl Request for SetPortMonitorRequest;
        type Response<'de> = Empty;
    }

    pub type SetSoloSafe;
    impl Endpoint for SetSoloSafe {
        impl Request for SetSoloSafeRequest;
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

    pub type SetBusInputAnalyze;
    impl Endpoint for SetBusInputAnalyze {
        impl Request for SetBusInputAnalyzeRequest;
        type Response<'de> = Empty;
    }

    pub type SetPortMeter;
    impl Endpoint for SetPortMeter {
        impl Request for SetPortMeterRequest;
        type Response<'de> = Empty;
    }

    pub type SetBusMeter;
    impl Endpoint for SetBusMeter {
        impl Request for SetBusMeterRequest;
        type Response<'de> = Empty;
    }

    pub type SetPortTrim;
    impl Endpoint for SetPortTrim {
        impl Request for SetPortTrimRequest;
        type Response<'de> = Empty;
    }

    pub type SetPortPolarity;
    impl Endpoint for SetPortPolarity {
        impl Request for SetPortPolarityRequest;
        type Response<'de> = Empty;
    }

    pub type SetPortBalance;
    impl Endpoint for SetPortBalance {
        impl Request for SetPortBalanceRequest;
        type Response<'de> = Empty;
    }

    pub type SetBusBalance;
    impl Endpoint for SetBusBalance {
        impl Request for SetBusBalanceRequest;
        type Response<'de> = Empty;
    }

    pub type SetBusInputBalance;
    impl Endpoint for SetBusInputBalance {
        impl Request for SetBusInputBalanceRequest;
        type Response<'de> = Empty;
    }

    pub type SetBusInputMeter;
    impl Endpoint for SetBusInputMeter {
        impl Request for SetBusInputMeterRequest;
        type Response<'de> = Empty;
    }

    pub type SetBusInputInsertion;
    impl Endpoint for SetBusInputInsertion {
        impl Request for SetBusInputInsertionRequest;
        type Response<'de> = Empty;
    }

    pub type SetBusInputChannels;
    impl Endpoint for SetBusInputChannels {
        impl Request for SetBusInputChannelsRequest;
        type Response<'de> = Empty;
    }

    pub type SetBusOutputChannels;
    impl Endpoint for SetBusOutputChannels {
        impl Request for SetBusOutputChannelsRequest;
        type Response<'de> = Empty;
    }

    pub type SetPortOutputChannels;
    impl Endpoint for SetPortOutputChannels {
        impl Request for SetPortOutputChannelsRequest;
        type Response<'de> = Empty;
    }

    pub type SetPortOutputInsertion;
    impl Endpoint for SetPortOutputInsertion {
        impl Request for SetPortOutputInsertionRequest;
        type Response<'de> = Empty;
    }

    pub type AddGraphLink;
    impl Endpoint for AddGraphLink {
        impl Request for AddGraphLinkRequest;
        type Response<'de> = Empty;
    }

    pub type SetGraphLinkRule;
    impl Endpoint for SetGraphLinkRule {
        impl Request for SetGraphLinkRuleRequest;
        type Response<'de> = Empty;
    }

    pub type RemoveGraphLink;
    impl Endpoint for RemoveGraphLink {
        impl Request for RemoveGraphLinkRequest;
        type Response<'de> = Empty;
    }

    pub type ReapplyGraphLink;
    impl Endpoint for ReapplyGraphLink {
        impl Request for ReapplyGraphLinkRequest;
        type Response<'de> = Empty;
    }

    pub type SetGraphLinkEnabled;
    impl Endpoint for SetGraphLinkEnabled {
        impl Request for SetGraphLinkEnabledRequest;
        type Response<'de> = Empty;
    }

    pub type AddPlugin;
    impl Endpoint for AddPlugin {
        impl Request for AddPluginRequest;
        type Response<'de> = Empty;
    }

    pub type RemovePlugin;
    impl Endpoint for RemovePlugin {
        impl Request for RemovePluginRequest;
        type Response<'de> = Empty;
    }

    pub type PlacePlugin;
    impl Endpoint for PlacePlugin {
        impl Request for PlacePluginRequest;
        type Response<'de> = Empty;
    }

    pub type SetPluginEnabled;
    impl Endpoint for SetPluginEnabled {
        impl Request for SetPluginEnabledRequest;
        type Response<'de> = Empty;
    }

    pub type SetPluginInsertion;
    impl Endpoint for SetPluginInsertion {
        impl Request for SetPluginInsertionRequest;
        type Response<'de> = Empty;
    }

    pub type SetPluginSetting;
    impl Endpoint for SetPluginSetting {
        impl<'de> Request for SetPluginSettingRequest<'de>;
        type Response<'de> = Empty;
    }

    pub type SetPluginSidechain;
    impl Endpoint for SetPluginSidechain {
        impl Request for SetPluginSidechainRequest;
        type Response<'de> = Empty;
    }

    pub type SetPluginOutput;
    impl Endpoint for SetPluginOutput {
        impl Request for SetPluginOutputRequest;
        type Response<'de> = Empty;
    }

    pub type SetPluginInChain;
    impl Endpoint for SetPluginInChain {
        impl Request for SetPluginInChainRequest;
        type Response<'de> = Empty;
    }

    pub type SetPluginTap;
    impl Endpoint for SetPluginTap {
        impl Request for SetPluginTapRequest;
        type Response<'de> = Empty;
    }

    pub type SetAnalyzerSetting;
    impl Endpoint for SetAnalyzerSetting {
        impl<'de> Request for SetAnalyzerSettingRequest<'de>;
        type Response<'de> = Empty;
    }

    pub type RemoveAnalyzerView;
    impl Endpoint for RemoveAnalyzerView {
        impl Request for RemoveAnalyzerViewRequest;
        type Response<'de> = Empty;
    }

    pub type SetPluginOutView;
    impl Endpoint for SetPluginOutView {
        impl Request for SetPluginOutViewRequest;
        type Response<'de> = Empty;
    }

    pub type RemovePluginOutView;
    impl Endpoint for RemovePluginOutView {
        impl Request for RemovePluginOutViewRequest;
        type Response<'de> = Empty;
    }

    pub type SetConfig;
    impl Endpoint for SetConfig {
        impl Request for SetConfigRequest;
        type Response<'de> = Empty;
    }

    pub type RemoveConfig;
    impl Endpoint for RemoveConfig {
        impl Request for RemoveConfigRequest;
        type Response<'de> = Empty;
    }

    pub type RawConfig;
    impl Endpoint for RawConfig {
        impl Request for RawConfigRequest;
        type Response<'de> = RawConfigResponse;
    }

    pub type AddSession;
    impl Endpoint for AddSession {
        impl Request for AddSessionRequest;
        type Response<'de> = AddSessionResponse;
    }

    pub type SetSessionConfig;
    impl Endpoint for SetSessionConfig {
        impl Request for SetSessionConfigRequest;
        type Response<'de> = Empty;
    }

    pub type SendToSession;
    impl Endpoint for SendToSession {
        impl Request for SendToSessionRequest;
        type Response<'de> = SendToSessionResponse;
    }

    pub type RemoveSession;
    impl Endpoint for RemoveSession {
        impl Request for RemoveSessionRequest;
        type Response<'de> = Empty;
    }

    pub type JoinSession;
    impl Endpoint for JoinSession {
        impl Request for JoinSessionRequest;
        type Response<'de> = Empty;
    }

    pub type ForceQuantum;
    impl Endpoint for ForceQuantum {
        impl Request for ForceQuantumRequest;
        type Response<'de> = Empty;
    }

    pub type MidiPanic;
    impl Endpoint for MidiPanic {
        impl Request for MidiPanicRequest;
        type Response<'de> = Empty;
    }

    pub type SetMidiLearn;
    impl Endpoint for SetMidiLearn {
        impl Request for SetMidiLearnRequest;
        type Response<'de> = Empty;
    }

    pub type SetAutostart;
    impl Endpoint for SetAutostart {
        impl Request for SetAutostartRequest;
        type Response<'de> = Empty;
    }

    pub type Restart;
    impl Endpoint for Restart {
        impl Request for RestartRequest;
        type Response<'de> = Empty;
    }

    // Recording tracks. Appended rather than filed beside the requests they
    // resemble, because wire identifiers are allocated in declaration order:
    // inserting one here would silently renumber every endpoint below it, and a
    // browser held open across the change would go on asking for what its number
    // used to mean.

    pub type AddTrack;
    impl Endpoint for AddTrack {
        impl Request for AddTrackRequest;
        type Response<'de> = Empty;
    }

    pub type SetTrackConfig;
    impl Endpoint for SetTrackConfig {
        impl Request for SetTrackConfigRequest;
        type Response<'de> = Empty;
    }

    pub type SetTrackTap;
    impl Endpoint for SetTrackTap {
        impl Request for SetTrackTapRequest;
        type Response<'de> = Empty;
    }

    pub type SetTrackArm;
    impl Endpoint for SetTrackArm {
        impl Request for SetTrackArmRequest;
        type Response<'de> = Empty;
    }

    pub type SetTrackState;
    impl Endpoint for SetTrackState {
        impl Request for SetTrackStateRequest;
        type Response<'de> = Empty;
    }

    pub type RemoveTrack;
    impl Endpoint for RemoveTrack {
        impl Request for RemoveTrackRequest;
        type Response<'de> = Empty;
    }

    pub type ReorderTrack;
    impl Endpoint for ReorderTrack {
        impl Request for ReorderTrackRequest;
        type Response<'de> = Empty;
    }

    pub type SetStripRecord;
    impl Endpoint for SetStripRecord {
        impl Request for SetStripRecordRequest;
        type Response<'de> = Empty;
    }

    pub type MoveSnippet;
    impl Endpoint for MoveSnippet {
        impl Request for MoveSnippetRequest;
        type Response<'de> = Empty;
    }

    pub type CutSnippet;
    impl Endpoint for CutSnippet {
        impl Request for CutSnippetRequest;
        type Response<'de> = Empty;
    }

    pub type RemoveSnippet;
    impl Endpoint for RemoveSnippet {
        impl Request for RemoveSnippetRequest;
        type Response<'de> = Empty;
    }

    pub type SetTransport;
    impl Endpoint for SetTransport {
        impl Request for SetTransportRequest;
        type Response<'de> = Empty;
    }

    pub type SnippetPeaks;
    impl Endpoint for SnippetPeaks {
        impl Request for SnippetPeaksRequest;
        type Response<'de> = SnippetPeaksResponse;
    }

    pub type ReorderSnippet;
    impl Endpoint for ReorderSnippet {
        impl Request for ReorderSnippetRequest;
        type Response<'de> = Empty;
    }

    pub type ResizeSnippet;
    impl Endpoint for ResizeSnippet {
        impl Request for ResizeSnippetRequest;
        type Response<'de> = Empty;
    }

    pub type CopySnippet;
    impl Endpoint for CopySnippet {
        impl Request for CopySnippetRequest;
        type Response<'de> = Empty;
    }

    pub type SetSnippetMute;
    impl Endpoint for SetSnippetMute {
        impl Request for SetSnippetMuteRequest;
        type Response<'de> = Empty;
    }

    pub type Undo;
    impl Endpoint for Undo {
        impl Request for UndoRequest;
        type Response<'de> = Empty;
    }

    pub type SetTrackFeed;
    impl Endpoint for SetTrackFeed {
        impl Request for SetTrackFeedRequest;
        type Response<'de> = Empty;
    }

    pub type SetTrackFold;
    impl Endpoint for SetTrackFold {
        impl Request for SetTrackFoldRequest;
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

    // Appended at the very end for the reason spelled out above the tracks
    // block: identifiers are allocated in declaration order, so the only place a
    // new one can go without renumbering something a browser is already asking
    // for is after everything else.

    pub type OpenLogs;
    impl Endpoint for OpenLogs {
        impl Request for OpenLogsRequest;
        type Response<'de> = Empty;
    }

    pub type Logs;
    impl Endpoint for Logs {
        impl Request for LogsRequest;
        type Response<'de> = LogsResponse;
    }

    pub type MidiMonitor;
    impl Endpoint for MidiMonitor {
        impl Request for MidiMonitorRequest;
        type Response<'de> = MidiMonitorResponse;
    }

    pub type ClearMidiMonitor;
    impl Endpoint for ClearMidiMonitor {
        impl Request for ClearMidiMonitorRequest;
        type Response<'de> = ClearMidiMonitorResponse;
    }

    pub type ClearControllerState;
    impl Endpoint for ClearControllerState {
        impl Request for ClearControllerStateRequest;
        type Response<'de> = Empty;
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
            #[derive(Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
            #[repr(transparent)]
            $vis struct $name(u64);

            /// **An identifier is the number it is and the text it prints as**,
            /// and which of the two is written is the mode's answer rather than
            /// the caller's: binary carries the number, and anything textual —
            /// the stored JSON, which is what every `*_config` table holds —
            /// carries the URL-safe base64 that identifier is called everywhere
            /// a person reads one.
            ///
            /// Hand-written rather than `#[musli(transparent)]` for exactly
            /// that: a transparent `u64` put a bare number in the column, which
            /// is not what the identifier is *named* by anywhere else — not in a
            /// key (`window[0x1f]` is `RawId`'s own spelling), not in a log, not
            /// in a filename, and not in the token a surface stores a control
            /// under. A row that has to be read against a running mixer is worth
            /// the two lines.
            ///
            /// One impl over any mode rather than one per mode, tested with
            /// `TypeId` the way musli tests its own (`impls::platform_tag`), so
            /// a mode this crate has never heard of still gets an answer.
            impl<M> Encode<M> for $name
            where
                M: 'static,
            {
                type Encode = Self;

                // `TypeId::of` is not const, so the bitwise fast path cannot be
                // claimed even for the binary side that would qualify.
                const IS_BITWISE_ENCODE: bool = false;

                #[inline]
                fn encode<E>(&self, encoder: E) -> Result<(), E::Error>
                where
                    E: Encoder<Mode = M>,
                {
                    if TypeId::of::<M>() == TypeId::of::<Text>() {
                        return encoder.collect_string(self);
                    }

                    encoder.encode_u64(self.0)
                }

                #[inline]
                fn as_encode(&self) -> &Self::Encode {
                    self
                }
            }

            impl<'de, M, A> Decode<'de, M, A> for $name
            where
                M: 'static,
                A: Allocator,
            {
                const IS_BITWISE_DECODE: bool = false;

                #[inline]
                fn decode<D>(decoder: D) -> Result<Self, D::Error>
                where
                    D: Decoder<'de, Mode = M, Allocator = A>,
                {
                    if TypeId::of::<M>() == TypeId::of::<Text>() {
                        let cx = decoder.cx();

                        return decoder.decode_unsized(|string: &str| {
                            string.parse().map_err(|error| cx.custom(error))
                        });
                    }

                    Ok(Self(decoder.decode_u64()?))
                }
            }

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

            impl From<RawId> for $name {
                #[inline]
                fn from(id: RawId) -> Self {
                    Self(id.get())
                }
            }

            impl From<$name> for RawId {
                #[inline]
                fn from(id: $name) -> Self {
                    RawId::new(id.get())
                }
            }

            impl FromStr for $name {
                type Err = ::base64::DecodeSliceError;

                #[inline]
                fn from_str(s: &str) -> Result<Self, Self::Err> {
                    use ::base64::Engine as _;
                    let mut bytes = [0u8; 8];

                    // **Exactly eight bytes, or it is not an identifier.**
                    // `decode_slice` fills what it can and leaves the rest of
                    // the buffer as it found it, which here is zeroed — so
                    // without this a short string decodes to a perfectly valid
                    // identifier that is not the one written down, and the empty
                    // string decodes to zero. Both are a wrong answer where the
                    // only useful answer is a refusal: an identifier is looked
                    // up, and one that names the wrong thing is worse than one
                    // that names nothing.
                    let written = ::base64::engine::general_purpose::URL_SAFE_NO_PAD
                        .decode_slice(s.as_bytes(), &mut bytes)?;

                    if written != bytes.len() {
                        return Err(::base64::DecodeError::InvalidLength(written).into());
                    }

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
    /// A persistent link between a livemix port and an external PipeWire port.
    pub struct GraphLinkId;
    /// One instantiated plugin in a chain.
    ///
    /// Plugins are stored one table per host kind, so an identifier is only
    /// unique within its own table. Everything that names a plugin names it as
    /// a [`ChainHost`] and a [`PluginId`] together, so uniqueness across tables
    /// is never relied on.
    pub struct PluginId;
    /// One saved way of looking at the mixer.
    pub struct SessionId;
    /// A fader that carries no signal of its own, only the strips assigned to
    /// it.
    pub struct DcaId;
    /// One recording track: a place to put a take of one strip, and a place to
    /// hear it back from.
    pub struct TrackId;
    /// One take: a stretch of one recording, placed on one lane.
    pub struct SnippetId;
    /// One recording: a file on the disk, and what it holds.
    ///
    /// Separate from the takes that play it, because one recording may be played
    /// by several — a cut leaves two over one recording and a copy makes a third,
    /// none of which touches a byte of audio.
    ///
    /// The identifier travels into the filename the recording is written under
    /// (see `livemix::tracks::file`), which is safe without escaping because
    /// every identifier here prints as URL-safe base64. That is also what keeps
    /// two recordings started in the same millisecond apart.
    pub struct RecordingId;
    /// One mixer of the workspace: a name, which strips it shows and how many
    /// at a time.
    ///
    /// Opaque and drawn at random for the same reason a [`WindowId`] is: a
    /// session is looked at from more than one screen, and a mixer numbered one
    /// past the highest is two browsers opening one at the same moment and each
    /// taking the other's stored arrangement for its own.
    pub struct MixId;
    /// One control surface of the workspace: a grid of live references to
    /// controls that live somewhere else.
    ///
    /// Opaque and drawn at random for the reason a [`MixId`] is: a session is
    /// looked at from more than one screen, and a surface numbered one past the
    /// highest is two browsers each taking the other's arrangement for its own.
    pub struct SurfaceId;
    /// One control surface: what it is called, what it looks like, and which of
    /// the desk's ports are joined to it.
    ///
    /// Opaque and drawn at random for the reason a [`SurfaceId`] is: what it
    /// names is a thing somebody made, not anything the graph handed out.
    pub struct ControllerId;
    /// One mapping: a message from a device, and the control it moves.
    ///
    /// Opaque and drawn at random for the reason a [`ControllerId`] is.
    pub struct MidiBindingId;
    /// One livemix instance this one is joined to.
    ///
    /// This machine's own name for a link, and only this machine's: a peer is
    /// configured on one side and the far end has no row for this one. Drawn at
    /// random rather than derived from the address, so that a desk moved to
    /// another port is the same peer.
    pub struct PeerId;
    /// One livemix *install*, as every machine it has ever been joined to knows
    /// it.
    ///
    /// **Not a [`PeerId`], and the two must not be confused.** That one is this
    /// machine's private name for a link it configured, so the end that answered
    /// has none — which is fine for saying where a link stands and useless for
    /// anything that has to be *stored* against the far machine. A subscription
    /// is exactly that, and either end may be the one holding it, so what it is
    /// keyed by has to be a name both ends have.
    ///
    /// Said in the greeting, generated once beside the key, and drawn at random
    /// rather than derived from anything: a host name is not unique on a stage,
    /// an address changes when a desk is moved, and the key is a credential that
    /// has no business in a row or a log.
    pub struct MachineId;
    /// One box of the workspace that several windows take turns in.
    ///
    /// A region is *found* rather than stored (it is the set of windows naming
    /// it, and it exists for as long as more than one of them does), so this
    /// names nothing that has a row of its own. Drawn at random for the reason a
    /// [`WindowId`] is: two screens making a tab group at the same moment must
    /// not make the same one.
    pub struct RegionId;
    /// One window of the workspace.
    ///
    /// Opaque, like every identifier here, and for a reason worth stating: a
    /// window used to be identified by *what it showed*, so its identity changed
    /// shape every time a new kind of window was added, and no two windows
    /// showing the same thing could exist. What a window shows is now something
    /// it carries rather than something it is, and an invariant like "settings
    /// opens in the window already showing settings" is a question asked of the
    /// windows that exist rather than a property of the number naming one.
    pub struct WindowId;
}

/// An identifier with the kind stripped off, as a [`ConfigKey`] segment carries
/// one.
///
/// Written `0x` and lower-case hex, which is what tells it from the two other
/// things that can stand between brackets: an index is decimal and a field
/// cannot begin with a digit. It carries no kind, because a key is only ever
/// read by something that already knows what it is a path *into* (`window[0x…]`
/// is a window whatever else is in the database), and a kind travelling with
/// the number was one more thing that had to agree for a key to resolve.
///
/// Converting to and from a concrete identifier is [`From`] and never fails.
#[derive(Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct RawId(u64);

impl RawId {
    /// An empty identifier.
    pub const EMPTY: Self = Self(0);

    /// Construct a raw identifier from a `u64`.
    #[inline]
    pub const fn new(id: u64) -> Self {
        Self(id)
    }

    /// The raw `u64` representation of the identifier.
    #[inline]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Test if this is the empty identifier.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl fmt::Display for RawId {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:#x}", self.0)
    }
}

impl fmt::Debug for RawId {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl FromStr for RawId {
    type Err = ParseRawIdError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        // The prefix is required rather than merely allowed: without it a hex
        // identifier of all digits would read as an index, and the two would
        // name different members of the same key.
        let Some(hex) = input.strip_prefix("0x") else {
            return Err(ParseRawIdError::MissingPrefix);
        };

        // Lower case only, so one identifier has one spelling and two keys
        // naming the same thing compare equal as text as well as as keys.
        if hex.is_empty() || hex.bytes().any(|b| b.is_ascii_uppercase()) {
            return Err(ParseRawIdError::InvalidId);
        }

        let id = u64::from_str_radix(hex, 16).map_err(|_| ParseRawIdError::InvalidId)?;
        Ok(Self(id))
    }
}

/// Why a [`RawId`] could not be parsed.
///
/// It carries no detail of the text, and is `Copy` for the same reason
/// [`ConfigKeyErrorKind`] is: a key reports a kind and a byte offset, and one
/// error in the chain that was not `Copy` would take that from all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseRawIdError {
    /// No `0x` in front of it.
    MissingPrefix,
    /// Not lower-case hex that fits in a 64-bit identifier.
    InvalidId,
}

impl fmt::Display for ParseRawIdError {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            ParseRawIdError::MissingPrefix => "expected `0x` before an identifier",
            ParseRawIdError::InvalidId => "not lower-case hex that fits in 64 bits",
        };

        f.write_str(message)
    }
}

impl core::error::Error for ParseRawIdError {}

impl SessionId {
    /// The session a client joins when it has chosen none.
    ///
    /// Zero, so a client that names nothing and a client that names the default
    /// are asking for the same thing. It is configured like any other session
    /// but cannot be removed, which is what makes it somewhere to fall back to.
    pub const DEFAULT: Self = Self::EMPTY;

    /// Whether this is the default session, the one session that always exists.
    #[inline]
    pub const fn is_default(self) -> bool {
        self.is_empty()
    }
}

/// Which set of application-level settings a key belongs to.
///
/// The same `key`/`payload` pair means two different things depending on this:
/// a global setting is one row for the whole machine, a session setting is one
/// row per session. A client only ever reads or writes the settings of the
/// session it has joined, so nothing outside the server names a session to
/// address them.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text)]
pub enum ConfigScope {
    /// Stored once for everyone: what livemix is doing, rather than how it is
    /// being looked at.
    #[musli(Text, name = "global")]
    Global,
    /// Stored per session: what one surface is showing.
    #[musli(Text, name = "session")]
    Session,
}

/// One row of one keyed configuration table: what a raw settings view is aimed
/// at.
///
/// **Everything livemix stores keyed is here**, because everything livemix
/// stores keyed is stored the same way — a `<thing>_config` table of key against
/// JSON payload — and a surface that reads one of them can read all of them.
/// What tells them apart is which row, which is the identifiers below.
///
/// [`RawTarget::Global`] and [`RawTarget::Session`] are the two application-level
/// scopes said in this vocabulary; see [`ConfigScope`], which is the same
/// distinction made where a *write* names it. A session names none, for the
/// reason a write does not: a client only ever reads the session it has joined.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[musli(Text, tag = "type")]
pub enum RawTarget {
    /// The `config` table: settings for the machine.
    #[default]
    #[musli(Text, name = "global")]
    Global,
    /// The `session_config` table, for the session this client has joined: the
    /// session's own name and colours beside the documents its surface is
    /// showing.
    #[musli(Text, name = "session")]
    Session,
    #[musli(Text, name = "port")]
    Port { id: PortId },
    #[musli(Text, name = "bus")]
    Bus { id: BusId },
    #[musli(Text, name = "dca")]
    Dca { id: DcaId },
    /// One send: `bus_input_link_config`, keyed by the pair it joins.
    #[musli(Text, name = "send")]
    Send { bus: BusId, port: PortId },
    /// One bus destination: `bus_output_link_config`.
    #[musli(Text, name = "bus-output")]
    BusOutput { bus: BusId, port: PortId },
    /// One direct out: `port_output_link_config`, which is a delivery with the
    /// bus taken out of it.
    #[musli(Text, name = "direct-out")]
    DirectOut { from: PortId, to: PortId },
    /// One effect: `port_plugins`/`bus_plugins` settings, which is where it
    /// stands in its chain *and* every parameter it has stored.
    #[musli(Text, name = "plugin")]
    Plugin { host: ChainHost, id: PluginId },
    #[musli(Text, name = "track")]
    Track { id: TrackId },
    /// One take: `snippet_config`.
    #[musli(Text, name = "snippet")]
    Snippet { id: SnippetId },
    /// One recording: `recording_config`, which is everything about the file it
    /// names.
    #[musli(Text, name = "recording")]
    Recording { id: RecordingId },
}

impl RawTarget {
    /// Whether this is one of the two application-level scopes, which are the
    /// only rows anything *removes*.
    ///
    /// Everywhere else off is a written `0` and a missing key is the default, so
    /// removing a row is not a thing a keyed table has a meaning for; see
    /// [`RemoveConfigRequest`].
    #[inline]
    pub fn scope(self) -> Option<ConfigScope> {
        match self {
            Self::Global => Some(ConfigScope::Global),
            Self::Session => Some(ConfigScope::Session),
            _ => None,
        }
    }
}

/// One thing somebody *made* inside a session: a mixer, a control surface.
///
/// **The two rows of `session_config` that are worth handing to another
/// session**, and the reason it is these two and nothing else: each is one
/// keyed row holding one arrangement, and each *outlives the window it is drawn
/// in* — so it is a thing rather than a state of the room. Everything else a
/// session holds is either about the room (`layout`, `window[0x…]`, `dock.left`)
/// or about the session itself (its name, its colours), and neither means
/// anything anywhere but where it is.
///
/// Carries the identifier because that is how the row is keyed, and the key is
/// the only thing that has to survive the trip; see [`SendToSessionRequest`],
/// where it is a preference rather than a promise.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type")]
pub enum SessionItem {
    #[musli(Text, name = "mix")]
    Mix { id: MixId },
    #[musli(Text, name = "surface")]
    Surface { id: SurfaceId },
}

impl SessionItem {
    /// The key this item's row is stored under, which is the one place either
    /// kind is spelled; see [`mix_key`] and [`surface_key`].
    #[inline]
    pub fn key(self) -> ConfigKey {
        match self {
            Self::Mix { id } => mix_key(id),
            Self::Surface { id } => surface_key(id),
        }
    }

    /// Which item a key names, if it names one at all.
    ///
    /// The inverse of [`SessionItem::key`], and what tells the two rows worth
    /// sending from every other session-scoped key: they arrive by one door and
    /// are sorted by answering here, exactly as [`window_of`] sorts a window's.
    #[inline]
    pub fn of(key: &ConfigKey) -> Option<Self> {
        if let Some(id) = mix_of(key) {
            return Some(Self::Mix { id });
        }

        Some(Self::Surface {
            id: surface_of(key)?,
        })
    }

    /// The same kind of thing under a fresh identifier: what a copy lands as
    /// where the one it asked for is already taken.
    ///
    /// Drawn at random rather than counted past the highest, which is the rule
    /// both identifiers are made under in the first place — see [`MixId`].
    #[cfg(feature = "rand")]
    #[inline]
    pub fn redrawn(self) -> Self {
        match self {
            Self::Mix { .. } => Self::Mix {
                id: MixId::random(),
            },
            Self::Surface { .. } => Self::Surface {
                id: SurfaceId::random(),
            },
        }
    }

    /// Whether it names anything at all. An empty identifier means nothing
    /// everywhere else here, and a row keyed by one is a row nothing can name.
    #[inline]
    pub fn is_empty(self) -> bool {
        match self {
            Self::Mix { id } => id.is_empty(),
            Self::Surface { id } => id.is_empty(),
        }
    }
}

/// Anything carrying a fader that a client can move.
///
/// Every strip moves through the one `UpdateState` request, and this is what
/// that request names.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type")]
pub enum ControlTarget {
    #[musli(Text, name = "port")]
    Port { id: PortId },
    /// One source feeding a bus. A bus's output side carries no fader of its
    /// own, it is the fader that everything through the bus passes, so only the
    /// input side is a control target.
    #[musli(Text, name = "bus-input")]
    BusInput { bus: BusId, port: PortId },
    #[musli(Text, name = "bus")]
    Bus { id: BusId },
    /// A DCA. It carries no signal, but it carries a fader, and everything that
    /// moves a fader moves this one the same way, which is what lets one
    /// request shape serve every strip on the surface.
    #[musli(Text, name = "dca")]
    Dca { id: DcaId },
}

/// What a DCA is assigned to.
///
/// A narrower set than [`ControlTarget`] on purpose: a DCA rides a strip's own
/// fader, and a bus's input side is a send rather than a strip, so there is no
/// fader there for a DCA to be riding. Making that a fact about the type rather
/// than a rule enforced at each layer is what keeps the four of them agreeing.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type")]
pub enum DcaTarget {
    #[musli(Text, name = "port")]
    Port { id: PortId },
    #[musli(Text, name = "bus")]
    Bus { id: BusId },
}

impl DcaTarget {
    /// The control target this assignment names, which is the same strip seen
    /// from the side that carries its fader.
    #[inline]
    pub fn control_target(self) -> ControlTarget {
        match self {
            DcaTarget::Port { id } => ControlTarget::Port { id },
            DcaTarget::Bus { id } => ControlTarget::Bus { id },
        }
    }
}

/// A strip livemix offers to the desktop as a volume control.
///
/// [`ControlTarget`] minus the send, and a type of its own for the reason
/// [`DcaTarget`] is one: a send is a route into a bus rather than a channel
/// anybody would look for in a panel. What a desktop volume widget is *for* is
/// the handful of things a user thinks of as "the sound" — a microphone, the
/// speakers, a group — and every one of those is a strip with a fader of its
/// own. Offering the sends as well would fill the panel with the mixer's
/// internals.
///
/// Its text form is what names one over D-Bus (`se.tedro.Livemix.Tray`), where
/// there is no room for a tagged enum: `port:1`, `bus:2`, `dca:3`. Parsed back
/// through [`FromStr`], so the panel's press and the mixer's model name the same
/// strip.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type")]
pub enum DesktopTarget {
    #[musli(Text, name = "port")]
    Port { id: PortId },
    #[musli(Text, name = "bus")]
    Bus { id: BusId },
    #[musli(Text, name = "dca")]
    Dca { id: DcaId },
}

impl DesktopTarget {
    /// The control target this names, which is the same strip seen from the side
    /// that carries its fader — and so what [`UpdateStateRequest`] moves.
    #[inline]
    pub fn control_target(self) -> ControlTarget {
        match self {
            DesktopTarget::Port { id } => ControlTarget::Port { id },
            DesktopTarget::Bus { id } => ControlTarget::Bus { id },
            DesktopTarget::Dca { id } => ControlTarget::Dca { id },
        }
    }
}

impl fmt::Display for DesktopTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DesktopTarget::Port { id } => write!(f, "port:{id}"),
            DesktopTarget::Bus { id } => write!(f, "bus:{id}"),
            DesktopTarget::Dca { id } => write!(f, "dca:{id}"),
        }
    }
}

impl FromStr for DesktopTarget {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (kind, id) = s.split_once(':').ok_or(())?;

        Ok(match kind {
            "port" => DesktopTarget::Port {
                id: id.parse().map_err(|_| ())?,
            },
            "bus" => DesktopTarget::Bus {
                id: id.parse().map_err(|_| ())?,
            },
            "dca" => DesktopTarget::Dca {
                id: id.parse().map_err(|_| ())?,
            },
            _ => return Err(()),
        })
    }
}

/// What a recording track is bound to.
///
/// The same two members [`DcaTarget`] names, and a type of its own all the same,
/// because it narrows for a different reason: a DCA is excluded from a DCA's
/// assignments to keep one fader from riding another, where a track taps a
/// *signal* and so names the two things that carry one. Two rules that happen to
/// arrive at the same pair today, and nothing that would keep them there if
/// either changed.
///
/// A send is deliberately not among them even though it has a tap of its own. A
/// send is a route rather than a strip, and the four points it could be tapped
/// at are the source port's — which is already a target here, so offering both
/// would be two ways of naming one signal.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type")]
pub enum TrackTarget {
    #[musli(Text, name = "port")]
    Port { id: PortId },
    #[musli(Text, name = "bus")]
    Bus { id: BusId },
}

impl TrackTarget {
    /// Where a track's meter and analyzer would read, which is the same strip
    /// seen as something that carries a level.
    #[inline]
    pub fn sample_target(self) -> SampleTarget {
        match self {
            TrackTarget::Port { id } => SampleTarget::Port { id },
            TrackTarget::Bus { id } => SampleTarget::Bus { id },
        }
    }

    /// The chain this track's tap points sit around.
    ///
    /// A track's [`Insertion`] is read against the same two chains a plugin is
    /// placed in, so resolving one to the other is asked here rather than at
    /// each of the three walks that has to do it.
    #[inline]
    pub fn chain_host(self) -> ChainHost {
        match self {
            TrackTarget::Port { id } => ChainHost::Port { id },
            TrackTarget::Bus { id } => ChainHost::Bus { id },
        }
    }

    /// The strip whose own arm has to agree before this track captures.
    #[inline]
    pub fn control_target(self) -> ControlTarget {
        match self {
            TrackTarget::Port { id } => ControlTarget::Port { id },
            TrackTarget::Bus { id } => ControlTarget::Bus { id },
        }
    }
}

/// The target of a sample.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type")]
pub enum SampleTarget {
    #[musli(Text, name = "port")]
    Port { id: PortId },
    /// One source feeding a bus, metered where its fader taps it. See
    /// [`ControlTarget::BusInput`].
    #[musli(Text, name = "bus-input")]
    BusInput { bus: BusId, port: PortId },
    #[musli(Text, name = "bus")]
    Bus { id: BusId },
    /// The signal as it leaves one plugin, which is the only point a plugin's
    /// own analyzer can honestly be drawn over its curve.
    ///
    /// A target of its own rather than an [`Insertion`] on the host, because
    /// there are only four of those and they sit around the *whole* chain: a
    /// plugin in the middle of one has no point among them, and asking for the
    /// nearest is asking to be shown a different signal. Every other target has
    /// four taps and this has exactly one, so the [`Insertion`] carried beside
    /// it is [`Insertion::Unknown`]: not a choice that was left unmade, but a
    /// question a plugin does not have.
    #[musli(Text, name = "plugin")]
    Plugin { host: ChainHost, id: PluginId },
    /// The signal one of a plugin's outputs is producing.
    ///
    /// **A meter and not a spectrum.** [`SampleTarget::Plugin`] is the one point
    /// a plugin's *analyzer* can honestly be drawn at; an output is one of
    /// several things a plugin makes, and each of them is a channel somebody
    /// routes — so each has a level beside its name in the matrix, exactly as a
    /// port's channel does. `output` indexes the descriptor, `0` being the main
    /// signal.
    ///
    /// **What is not rendered reads silence**, and that is the honest answer: an
    /// output nothing carries on with and nothing taps is not computed at all,
    /// and running a reverb's wet stage to draw a bar nobody is listening to
    /// would be the picture deciding what the DSP does.
    #[musli(Text, name = "plugin-out")]
    PluginOut {
        host: ChainHost,
        id: PluginId,
        output: u8,
    },
}

impl SampleTarget {
    /// The point a spectrum of this target is keyed at.
    ///
    /// A plugin hands the chain one signal and so has one tap; everything else
    /// is asked which of its four points is meant. Both ends of the wire resolve
    /// it through here, so there is nothing for them to disagree about.
    ///
    /// A plugin with several outputs does not change that: it is read at
    /// whichever one the chain carries on with (see [`SetPluginOutputRequest`]),
    /// because that is what the slot contributed. The others leave the chain
    /// entirely, and something reading one is reading the destination it went
    /// to.
    #[inline]
    pub fn tap(self, insertion: Insertion) -> Insertion {
        match self {
            SampleTarget::Plugin { .. } | SampleTarget::PluginOut { .. } => Insertion::Unknown,
            _ => insertion,
        }
    }
}

/// What a plugin chain is attached to.
///
/// This is what selects which pair of tables a plugin lives in, `port_plugins`
/// or `bus_plugins`, so it is never itself a stored column. Nothing in the
/// schema is polymorphic over it.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type")]
pub enum ChainHost {
    /// The chain of an input or output port.
    #[musli(Text, name = "port")]
    Port { id: PortId },
    /// The chain of a mix bus, around its fader.
    #[musli(Text, name = "bus")]
    Bus { id: BusId },
}

/// Which builtin plugin an instance is.
///
/// Serialized as the text the user sees, `builtin:<name>`, so the database says
/// what a row is without a discriminant table to consult. Only builtin plugins
/// exist today; the prefix is what leaves room for anything else.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PluginKind {
    /// A parametric equalizer with switchable high-pass and low-pass filters.
    #[musli(Text, name = "builtin:eq")]
    Eq,
    /// A compressor with a soft knee.
    #[musli(Text, name = "builtin:compressor")]
    Compressor,
    /// A downward expander, which at high ratios is a noise gate.
    #[musli(Text, name = "builtin:expander")]
    Expander,
    /// An algorithmic reverb, carrying its dry and wet signals separately.
    #[musli(Text, name = "builtin:reverb")]
    Reverb,
    /// A source of noise or a tone, mixed over whatever it was handed.
    #[musli(Text, name = "builtin:generator")]
    Generator,
    /// A peak limiter with lookahead, which holds a ceiling rather than a ratio.
    #[musli(Text, name = "builtin:limiter")]
    Limiter,
    /// A plain time offset, for aligning one source against another.
    #[musli(Text, name = "builtin:align")]
    Align,
    /// An echo: a delay that feeds back, damped as it repeats.
    #[musli(Text, name = "builtin:delay")]
    Delay,
}

impl PluginKind {
    /// Every builtin plugin, in the order they are offered.
    pub const ALL: &'static [PluginKind] = &[
        PluginKind::Eq,
        PluginKind::Compressor,
        PluginKind::Expander,
        PluginKind::Reverb,
        PluginKind::Delay,
        PluginKind::Limiter,
        PluginKind::Align,
        PluginKind::Generator,
    ];

    /// The stable string this plugin is stored and displayed as.
    #[inline]
    pub fn short(self) -> &'static str {
        match self {
            PluginKind::Eq => "builtin:eq",
            PluginKind::Compressor => "builtin:compressor",
            PluginKind::Expander => "builtin:expander",
            PluginKind::Reverb => "builtin:reverb",
            PluginKind::Generator => "builtin:generator",
            PluginKind::Limiter => "builtin:limiter",
            PluginKind::Align => "builtin:align",
            PluginKind::Delay => "builtin:delay",
        }
    }

    /// A human-readable name for the plugin.
    #[inline]
    pub fn label(self) -> &'static str {
        match self {
            PluginKind::Eq => "Equalizer",
            PluginKind::Compressor => "Compressor",
            PluginKind::Expander => "Expander",
            PluginKind::Reverb => "Reverb",
            PluginKind::Generator => "Generator",
            PluginKind::Limiter => "Limiter",
            PluginKind::Align => "Alignment",
            PluginKind::Delay => "Delay",
        }
    }

    /// The few characters a plugin is known by where a whole name will not fit,
    /// such as one slot of a chain drawn down the width of a mixer strip.
    #[inline]
    pub fn tag(self) -> &'static str {
        match self {
            PluginKind::Eq => "EQ",
            PluginKind::Compressor => "CMP",
            PluginKind::Expander => "EXP",
            PluginKind::Reverb => "RVB",
            PluginKind::Generator => "GEN",
            PluginKind::Limiter => "LIM",
            PluginKind::Align => "ALN",
            PluginKind::Delay => "DLY",
        }
    }
}

impl fmt::Display for PluginKind {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.short())
    }
}

impl FromStr for PluginKind {
    type Err = ();

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "builtin:eq" => Ok(PluginKind::Eq),
            "builtin:compressor" => Ok(PluginKind::Compressor),
            "builtin:expander" => Ok(PluginKind::Expander),
            "builtin:reverb" => Ok(PluginKind::Reverb),
            "builtin:generator" => Ok(PluginKind::Generator),
            "builtin:limiter" => Ok(PluginKind::Limiter),
            "builtin:align" => Ok(PluginKind::Align),
            "builtin:delay" => Ok(PluginKind::Delay),
            _ => Err(()),
        }
    }
}

/// Written as text; read back through [`FromStr`] by the loader rather than by
/// a `FromColumn` impl. A plugin whose kind we do not recognize cannot be
/// instantiated as anything, and there is no sentinel it could safely decode
/// to, so the row has to be skipped, which a column decoder has no way to do
/// without failing the whole query.
#[cfg(feature = "sqll")]
impl ::sqll::BindValue for PluginKind {
    #[inline]
    fn bind_value(&self, stmt: &mut ::sqll::Statement, index: ::sqll::Index) -> ::sqll::Result<()> {
        self.short().bind_value(stmt, index)
    }
}

/// Everything a keyed configuration value can be.
///
/// **`musli::value::Value` rather than an enum of our own.** A stored setting is
/// a number, a flag or a name, and a type that says so already exists in a
/// dependency this crate already has — one that reads a number written either
/// way as either, which is what an enum of ours had to be taught.
///
/// **The allocator is pinned, so this is an alias and not the type itself.** A
/// value is a leaf — a number, a flag, a name — and nothing is gained by
/// threading an allocator through the model for it, so every one of the couple
/// of hundred places a value is named would say `Global` and say it identically.
/// Written once here, they say what they mean and there is one place to change
/// should a value ever need an allocator of its own. Anything genuinely generic
/// over the allocator names `musli::value::Value` directly.
///
/// **Decoding one asks the decoder what it is looking at**, which only a
/// self-describing format can answer — so the websocket negotiates
/// [`Format::Descriptive`] (`crates/web/src/main.rs`) where it would otherwise
/// speak `musli::wire`. That is safe to rely on because neither peer may write
/// anything until the format is settled, the opening burst of state included.
/// Every wire type carrying a value says `#[musli(global)]`, since the allocator
/// has to be pinned for one to live in a derived struct.
///
/// In the database it is JSON, which is the other place a value is written
/// down; see [`ValueExt::to_json`] and [`value_from_json`].
///
/// [`Format::Descriptive`]: musli_web::api::Format::Descriptive
///
/// **What survives is the reading, not the storage class.** JSON cannot tell
/// `120` from `120.0`, so a real written whole comes back as an integer — which
/// is why every accessor below is forgiving about which it was given, and why
/// nothing compares two values for equality to decide whether a setting moved.
/// What a value *means* is not its own business either: for a plugin the
/// parameter descriptor says whether `1` is a boolean or the second variant of
/// an enum, and for a port the key does.
pub type Value = musli::value::Value<Global>;

/// The allocator every [`Value`] is held in. Exported because the bounds that
/// name one ([`ValueExt::decode`]) are written against it.
pub use musli::alloc::Global;

/// Reading a [`Value`] as the handful of things livemix stores in one, and
/// writing one down.
///
/// An extension trait rather than free functions, because these read at the call
/// site the way an enum's accessors would — and because what they add is
/// *forgiveness*: a value musli cannot decode as what was asked for is a setting
/// left at its default here, never a load that fails.
pub trait ValueExt {
    /// The value as whatever it was written from.
    ///
    /// **The one door**: every reading below is this with the type filled in,
    /// and anything a `*_config` table holds that is not a scalar — a graph
    /// link's rule, a versioned settings envelope — comes back through it too.
    /// A type is read out of a stored value by implementing [`musli::Decode`]
    /// in [`Text`] mode, rather than by a helper here that spells out the
    /// same conversion by hand.
    ///
    /// **Text mode, matching [`Self::to_json`]**, so a value written by
    /// `musli::json` and read by this is the same value: named fields rather
    /// than field order, and an enum spelled as the word the column holds.
    ///
    /// `None` for anything that does not decode, which reads as an absent row
    /// and therefore as the key never having been written — the same
    /// forgiveness a key with no [`ConfigField`] is given.
    fn decode<'de, T>(&'de self) -> Option<T>
    where
        T: Decode<'de, Text, Global>;

    /// The value as an integer, if it can be read as one. A real truncates,
    /// which is musli's own rule for reading a number as an integer.
    fn as_i64(&self) -> Option<i64>;

    /// The value as a real. An integer widens, since the distinction is about
    /// how it was written rather than what it denotes.
    fn as_f64(&self) -> Option<f64>;

    /// The value as a boolean, which is how a toggle is stored. A number reads
    /// as one too — `0` is off and anything else is on — because that is what a
    /// flag written before there was anywhere better to put it looks like.
    fn as_bool(&self) -> Option<bool>;

    /// The value as text, if it is text.
    fn as_string(&self) -> Option<String>;

    /// The value as the JSON one row of a `*_config` table holds.
    ///
    /// **Every keyed table stores JSON**, so a database livemix wrote can be
    /// read by anything that reads JSON rather than only by something that knows
    /// which storage class each key was written with. `None` for a value with no
    /// JSON of its own, which nothing keyed produces.
    fn to_json(&self) -> Option<String>;

    /// The same JSON as [`Self::to_json`], laid out to be read: two spaces per
    /// level of nesting, one member to a line.
    ///
    /// It is the same encoder writing the same value, so what is laid out here
    /// and what a row holds are the one document rather than two spellings of
    /// it — which is what makes it safe for a surface to show this and save
    /// what [`Self::to_json`] writes.
    fn to_pretty_json(&self) -> Option<String>;
}

impl ValueExt for Value {
    #[inline]
    fn decode<'de, T>(&'de self) -> Option<T>
    where
        T: Decode<'de, Text, Global>,
    {
        musli::value::decode_text::<T>(self).ok()
    }

    #[inline]
    fn as_i64(&self) -> Option<i64> {
        self.decode::<i64>()
    }

    #[inline]
    fn as_f64(&self) -> Option<f64> {
        self.decode::<f64>()
    }

    #[inline]
    fn as_bool(&self) -> Option<bool> {
        if let Some(value) = self.decode::<bool>() {
            return Some(value);
        }

        Some(self.as_i64()? != 0)
    }

    #[inline]
    fn as_string(&self) -> Option<String> {
        self.decode::<String>()
    }

    #[inline]
    fn to_json(&self) -> Option<String> {
        musli::json::to_string(self).ok()
    }

    #[inline]
    fn to_pretty_json(&self) -> Option<String> {
        musli::json::to_string_pretty(self).ok()
    }
}

/// One graph link, as the keyed row on its port holds it.
///
/// **A keyed value is not only a scalar.** The rule is a tree and the rest is
/// three small fields, so what the row holds is the whole of a link as one JSON
/// object — which is what a keyed value being `musli::value::Value` and a column
/// being JSON together buy: a table of its own would be five columns and an
/// index, for something that belongs to exactly one port and is only ever asked
/// for by that port.
///
/// The port itself is not in here: it is the row the value sits on.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct GraphLinkConfig {
    /// Which channel of the port the link is attached to; `0` for a mono port.
    pub channel: u32,
    /// The direction of the livemix port, which decides which side of the graph
    /// the far end is looked for on.
    pub direction: Direction,
    /// What this link is looking for, over the properties a graph port and its
    /// owning node publish.
    pub rule: Rule,
    /// Whether the link is active.
    pub enabled: bool,
}

/// Write something down as a [`Value`], so a keyed row can hold it.
///
/// The counterpart of [`ValueExt::decode`], and a free function where that is a
/// method because it is the *source* type this is about rather than the value:
/// there is nothing to call it on yet.
///
/// **Text mode, matching [`ValueExt::to_json`]**, so the JSON in the column is
/// keyed by name rather than by field order — a row a person can read, and one
/// a later build can grow a field in.
#[inline]
pub fn value_of<T>(value: &T) -> Option<Value>
where
    T: ?Sized + musli::Encode<musli::mode::Text>,
{
    musli::value::encode_text(value).ok()
}

/// A value read back out of a `*_config` table.
///
/// `None` for JSON this build cannot read, which reads as an absent row and
/// therefore as the key's default — the same forgiveness a key with no
/// [`ConfigField`] is given.
///
/// **Text mode, matching [`ValueExt::to_json`]**: `musli::json` speaks it, so a
/// value written by one and read by the other is the same value — **with one
/// exception, which has already cost a feature.**
///
/// An **externally tagged** enum does not survive the trip. `{"strip": {…}}`
/// nests its payload into an inner object, and what comes back does not decode
/// to the type that wrote it. It round-trips through `musli::value` alone, so
/// a test that stops at [`value_of`] proves nothing about the column — which is
/// exactly how every MIDI mapping came to be dropped at load while a test named
/// `a_mapping_round_trips_through_its_row` passed. See [`crate::MidiMapping`].
///
/// Safe: scalars, strings, plain structs, unit-only enums (a bare string), and
/// enums tagged internally with `#[musli(tag = "…")]` **whose variants carry
/// named fields**. An internally tagged *tuple* variant is worse still and does
/// not even survive [`value_of`] — see [`crate::ControlStrip`] for the full
/// three-shape table.
///
/// **A persisted type holding any enum variant that carries something needs a
/// round-trip test through this function rather than through `Value`**, which
/// is what [`crate::stored`]'s guard is.
#[inline]
pub fn value_from_json(text: &str) -> Option<Value> {
    musli::json::from_str::<Value>(text).ok()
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
    /// The direction something facing this one has.
    ///
    /// A livemix input is fed by a graph *output*, and a livemix output feeds a
    /// graph *input*. Stated once because both the server, when it decides what
    /// a link may reach, and every surface that lists what it reaches have to
    /// agree about it, and a rule broad enough to name a whole node names both
    /// sides of it.
    #[inline]
    pub fn opposite(self) -> Self {
        match self {
            Direction::Input => Direction::Output,
            Direction::Output => Direction::Input,
        }
    }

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

/// Stored as an integer, like [`Kind`] and [`Insertion`]: `Input` as `1` and
/// `Output` as `2`. Zero is left unused as the same "never written" sentinel
/// those two reserve, and decodes to `Input`, the direction a row falls back to
/// rather than failing the whole load.
#[cfg(feature = "sqll")]
impl ::sqll::FromColumn<'_> for Direction {
    type Type = ::sqll::ty::Integer;

    #[inline]
    fn from_column(stmt: &::sqll::Statement, index: ::sqll::ty::Integer) -> ::sqll::Result<Self> {
        let value = i64::from_column(stmt, index)?;

        Ok(match value {
            2 => Direction::Output,
            _ => Direction::Input,
        })
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::BindValue for Direction {
    #[inline]
    fn bind_value(&self, stmt: &mut ::sqll::Statement, index: ::sqll::Index) -> ::sqll::Result<()> {
        let value: i64 = match self {
            Direction::Input => 1,
            Direction::Output => 2,
        };

        value.bind_value(stmt, index)
    }
}

/// Where a signal is tapped, by a meter and analyzer, or by a bus route reading
/// its source, relative to the fader and the plugin chains around it.
///
/// A channel strip runs `pre-fader chain -> fader -> post-fader chain`, which
/// gives four distinct points a tap can sit at. The two `Effects` variants sit
/// after the chain on their side of the fader; the two plain ones sit ahead of
/// it. A host with no plugins in a chain makes the two variants on that side
/// identical, which is why the plain ones remain the defaults.
///
/// The same type also records which of a host's two chains a *plugin* sits in.
/// A plugin is only ever stored as `PreFader` or `PostFader`, there is no chain
/// for it to sit after other than the one it is in, and everything that places
/// plugins splits on [`Insertion::is_post_fader`] alone.
///
/// Serialized to the database as an integer via [`sqll::ty::Integer`]: the
/// `Unknown` sentinel is encoded as `0`, `PreFader` as `1`, `PostFader` as `2`,
/// `PreFaderEffects` as `3` and `PostFaderEffects` as `4`. `Unknown` behaves
/// exactly as `PostFader` at runtime, so a defaulted or unrecognized value
/// falls back to the safe post-fader default.
///
/// The variants are declared in signal order, so the derived ordering runs from
/// the head of the strip to its tail.
#[derive(Default, Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Insertion {
    /// Unknown/unspecified; encoded as `0` and treated as
    /// [`Insertion::PostFader`].
    #[musli(Text, name = "unknown")]
    Unknown,
    /// Ahead of the fader and ahead of the pre-fader chain: the raw signal as
    /// the strip received it.
    #[musli(Text, name = "pre")]
    PreFader,
    /// Ahead of the fader but after the pre-fader chain, so the chain's work is
    /// included and the fader's is not.
    #[musli(Text, name = "pre-fx")]
    PreFaderEffects,
    /// After the fader but ahead of the post-fader chain.
    #[musli(Text, name = "post")]
    PostFader,
    /// After the fader and after the post-fader chain: the finished signal, as
    /// it leaves the strip.
    #[musli(Text, name = "post-fx")]
    #[default]
    PostFaderEffects,
}

/// Where a plugin's detector reads, when it is keyed off another strip.
///
/// A link rather than a port identifier, and that is the whole reason it is
/// stored as one. Which strip is only the first of three questions:
///
/// - **Where on it.** A key taken ahead of that strip's fader follows what the
///   source *is*; one taken after it follows what the source is *contributing*:
///   the difference between a microphone that is switched on and one that is
///   being spoken into.
/// - **Which channels.** A stereo source feeding a detector is the same
///   question a source feeding a bus asks, and is answered the same way, by a
///   [`ChannelMap`]. [`ChannelMap::AUTO`] is the natural fold, which is what an
///   unset map means everywhere else.
///
/// Three fields with their own meanings is a row in a table of its own, not a
/// column beside the plugin.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct Sidechain {
    /// The port the detector reads. [`PortId::EMPTY`] is not keyed at all, and
    /// is what every plugin is until it is told otherwise.
    pub port: PortId,
    /// Where on that port's strip the key is tapped.
    pub insertion: Insertion,
    /// Which of the source's channels reach which of the detector's.
    pub channels: ChannelMap,
}

impl Sidechain {
    /// Not keyed: the detector reads the plugin's own input.
    pub const NONE: Sidechain = Sidechain {
        port: PortId::EMPTY,
        insertion: Insertion::PostFader,
        channels: ChannelMap::AUTO,
    };

    /// A key from `port`, tapped at `insertion`, folded by `channels`.
    #[inline]
    pub const fn new(port: PortId, insertion: Insertion, channels: ChannelMap) -> Self {
        Self {
            port,
            insertion,
            channels,
        }
    }

    /// Whether this names a source at all.
    #[inline]
    pub const fn is_keyed(self) -> bool {
        !self.port.is_empty()
    }
}

/// Where one of a plugin's outputs is delivered, beyond the chain it sits in.
///
/// The other half of sidechain routing, and deliberately not the same shape as
/// [`Sidechain`]. A detector has exactly one input, so a key is *one* link and
/// making a second breaks the first; an output is a source like any other source
/// in this mixer, so it may feed as many destinations as it is pointed at, and
/// each of them is a row of its own.
///
/// A destination is an **output port**. It is not a bus: a bus takes its sources
/// through the fader of the strip they sit on, and there is no fader on a tap:
/// what a tap carries is the signal the plugin produced, at the level it
/// produced it. Delivering that into a bus would put a send in the mix that no
/// strip on the surface can be found to ride.
///
/// The tap does not follow the host strip's fader, its mute or its solo, for the
/// same reason: it leaves the chain where the plugin is, which is *inside* the
/// strip rather than at the end of it. That is what makes a reverb's wet output
/// usable as a return feeding a different pair of speakers, which is the whole
/// point of having one.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct PluginTap {
    /// Which of the plugin's outputs this carries, as its descriptor indexes
    /// them. Output `0` is the main signal, which also carries on down the
    /// chain: tapping it is legitimate rather than a mistake — it is that
    /// signal taken where the *plugin* is, which the strip's fader never
    /// reaches. (A [`PortOutputUpdatedEvent`] is the other thing called a direct
    /// out, and it is the opposite: it leaves at the end of the strip and does
    /// carry the fader.)
    pub output: u8,
    /// The output port it is delivered to.
    pub port: PortId,
    /// Which of the plugin's channels reach which of the destination's.
    ///
    /// A map that assigns nothing delivers nothing, which is how a tap is
    /// broken, exactly as unticking the last cell of a bus output link is.
    /// [`ChannelMap::AUTO`] is the natural fold.
    pub channels: ChannelMap,
}

impl PluginTap {
    /// A tap of `output` into `port`, folded by `channels`.
    #[inline]
    pub const fn new(output: u8, port: PortId, channels: ChannelMap) -> Self {
        Self {
            output,
            port,
            channels,
        }
    }

    /// Whether this tap names a destination at all.
    #[inline]
    pub const fn is_routed(self) -> bool {
        !self.port.is_empty()
    }
}

/// Where a direct out reads its source until somebody moves it: as the channel
/// finally leaves the strip.
///
/// A **direct out** is one input port delivered straight to an output port, with
/// no bus in between; see [`PortOutputUpdatedEvent`]. It is the link a mixing
/// desk has had for far longer than it has had a matrix, and it exists because a
/// bus is a *mix*: sending one channel to one destination through one is a bus
/// nobody named, a master fader nobody rides and two links where one would do —
/// which is the ordinary case on a desktop, the microphone that goes to the call
/// and nowhere else.
///
/// It carries **no fader**: what rides it is the source strip's own, which is
/// the one on the surface. A level of its own would be a level with no strip
/// anywhere to move it — the argument [`PluginTap`] makes about a bus, from the
/// other end.
///
/// **This is the default, not the rule.** It was a constant for as long as there
/// was nowhere to set one — a stored field nothing on any surface could set is a
/// setting claimed and not offered — and a route reading somewhere earlier than
/// the end of the strip is the ordinary pre-fader send every desk has, so the
/// surface offers it and `port_output_links` carries the column. What is left
/// here is what a route means when nobody has said otherwise, which is also what
/// [`Insertion::Unknown`] resolves to on this link: every row written before the
/// column existed has always read here.
///
/// Note that is *not* [`Insertion::Unknown`]'s general answer, which is
/// [`Insertion::PostFader`]. A direct out is the one place the two differ, and
/// it differs because reading a channel as it leaves the strip is what routing
/// it somewhere ordinarily means.
pub const DIRECT_OUT_INSERTION: Insertion = Insertion::PostFaderEffects;

impl Insertion {
    /// Where a direct out carrying this reads, resolving the never-written
    /// sentinel to [`DIRECT_OUT_INSERTION`].
    ///
    /// One place, because both ends resolve it: a browser drawing the tap and
    /// the audio thread reading it have to agree, and a point drawn on a surface
    /// that is not the point the signal is taken from is a routing bug nothing
    /// shows.
    #[inline]
    pub const fn direct_out(self) -> Self {
        match self {
            Insertion::Unknown => DIRECT_OUT_INSERTION,
            other => other,
        }
    }
}

impl Insertion {
    /// How this is stored, as an integer.
    ///
    /// **One conversion, used by both homes a stored value has**: a column
    /// (through [`sqll::BindValue`]) and a keyed row (through
    /// [`Value::Int`]). Written twice, the two would eventually disagree
    /// about a number, and a tap point read back as a different point is a
    /// meter that quietly moved.
    #[inline]
    pub const fn to_stored(self) -> i64 {
        match self {
            Insertion::Unknown => 0,
            Insertion::PreFader => 1,
            Insertion::PreFaderEffects => 2,
            Insertion::PostFader => 3,
            Insertion::PostFaderEffects => 4,
        }
    }

    /// And back. A future or corrupt discriminant decodes to the
    /// post-fader-behaving sentinel rather than failing the load.
    #[inline]
    pub const fn from_stored(value: i64) -> Self {
        match value {
            1 => Insertion::PreFader,
            2 => Insertion::PreFaderEffects,
            3 => Insertion::PostFader,
            4 => Insertion::PostFaderEffects,
            _ => Insertion::Unknown,
        }
    }

    /// Every insertion point, in signal order. `Unknown` is a decoding sentinel
    /// rather than a choice, so it is not offered.
    pub const ALL: [Insertion; 4] = [
        Insertion::PreFader,
        Insertion::PreFaderEffects,
        Insertion::PostFader,
        Insertion::PostFaderEffects,
    ];

    /// The two fader-relative insertion points, which is all a plugin can be
    /// placed at.
    pub const CHAINS: [Insertion; 2] = [Insertion::PreFader, Insertion::PostFader];

    /// Whether this insertion point sits after the fader.
    ///
    /// `PostFader`, `PostFaderEffects` and the `Unknown` sentinel all count as
    /// post-fader, matching the default behavior applied to existing rows.
    #[inline]
    pub fn is_post_fader(self) -> bool {
        !matches!(self, Insertion::PreFader | Insertion::PreFaderEffects)
    }

    /// Whether this insertion point sits after the plugin chain on its own side
    /// of the fader.
    ///
    /// A tap that does not is unaffected by anything in that chain, which is
    /// what lets an analyzer show a signal as it was before an equalizer shaped
    /// it.
    #[inline]
    pub fn has_effects(self) -> bool {
        matches!(
            self,
            Insertion::PreFaderEffects | Insertion::PostFaderEffects
        )
    }

    /// How many distinct points a signal can be tapped at.
    ///
    /// Four rather than five: `Unknown` is a decoding sentinel and answers the
    /// predicates below exactly as [`Insertion::PostFader`] does, so it is the
    /// same tap rather than one of its own.
    pub const TAPS: usize = 4;

    /// Which of the [`Insertion::TAPS`] points this one is.
    ///
    /// The pair of predicates *is* a tap's identity (two points a host cannot
    /// tell apart are the same block), so the index is built from them rather
    /// than from the variant, and two insertions that compare equal for tapping
    /// cannot land in different slots.
    #[inline]
    pub fn tap_index(self) -> usize {
        (usize::from(self.is_post_fader()) << 1) | usize::from(self.has_effects())
    }

    /// The insertion point one of the [`Insertion::TAPS`] slots stands for.
    ///
    /// The inverse of [`Insertion::tap_index`], for anything that walks the
    /// slots and has to name the point it is looking at. Out of range answers
    /// with the default rather than failing, matching how every other stored
    /// insertion decodes.
    #[inline]
    pub fn from_tap_index(index: usize) -> Insertion {
        match index {
            0 => Insertion::PreFader,
            1 => Insertion::PreFaderEffects,
            2 => Insertion::PostFader,
            _ => Insertion::PostFaderEffects,
        }
    }

    /// Whether this insertion point taps the signal ahead of the pre-fader
    /// chain, which is the only point that has to be kept a copy of: the chain
    /// processes in place and everything else is downstream of it.
    #[inline]
    pub fn taps_dry(self) -> bool {
        matches!(self, Insertion::PreFader)
    }

    /// The equivalent insertion point restricted to the two fader-relative
    /// ones, for a target with no chains to sit around, a bus route's own
    /// meter, or a plugin's placement.
    #[inline]
    pub fn to_chain(self) -> Insertion {
        if self.is_post_fader() {
            Insertion::PostFader
        } else {
            Insertion::PreFader
        }
    }

    /// A short, stable string for the insertion point.
    #[inline]
    pub fn short(self) -> &'static str {
        match self {
            Insertion::Unknown => "unknown",
            Insertion::PreFader => "pre",
            Insertion::PreFaderEffects => "pre-fx",
            Insertion::PostFader => "post",
            Insertion::PostFaderEffects => "post-fx",
        }
    }

    /// A human-readable label for the insertion point.
    #[inline]
    pub fn label(self) -> &'static str {
        match self {
            Insertion::PostFader => "Post-fader",
            Insertion::PreFader => "Pre-fader",
            Insertion::PreFaderEffects => "Pre-fader + FX",
            Insertion::Unknown | Insertion::PostFaderEffects => "Post-fader + FX",
        }
    }
}

/// One plugin, as the chain-placement rules below see it.
///
/// Both ends of the wire arrange a chain: the server because it owns it, the
/// client because it applies a move to its own copy as it sends it, the change
/// never being reported back to whoever made it. Two implementations of the
/// arithmetic would be a plugin that jumps when the server's word arrives, so
/// there is one, here, and each end says only what its own plugin is.
pub trait ChainPlugin {
    fn plugin_id(&self) -> PluginId;
    fn insertion(&self) -> Insertion;
    fn set_insertion(&mut self, insertion: Insertion);
    fn set_order(&mut self, order: u32);
}

/// Number a chain by its own order, which is what `ord` means.
pub fn renumber_chain<P>(chain: &mut [P])
where
    P: ChainPlugin,
{
    for (index, plugin) in chain.iter_mut().enumerate() {
        plugin.set_order(index as u32);
    }
}

/// Where in a whole chain the `position`-th gap of one side lands.
///
/// A chain is one run holding both sides of the fader, so a gap addressed
/// against a side has to be resolved against the run before anything can be put
/// in it, including the empty cases, where the side being aimed at has no
/// member to count from and the answer is the fader's own place in the run.
///
/// Shared because it is asked twice for what has to be one answer: by
/// [`place_plugin`], moving something already in the chain, and by
/// [`open_chain_gap`], making room for something the server has yet to name.
/// The two disagreeing is a plugin that lands in a different slot on the screen
/// that asked for it than on every other.
pub fn chain_destination<P>(chain: &[P], insertion: Insertion, position: usize) -> usize
where
    P: ChainPlugin,
{
    chain
        .iter()
        .enumerate()
        .filter(|(_, plugin)| plugin.insertion().to_chain() == insertion)
        .nth(position)
        .map(|(index, _)| index)
        .or_else(|| {
            chain
                .iter()
                .rposition(|plugin| plugin.insertion().to_chain() == insertion)
                .map(|index| index + 1)
        })
        .unwrap_or_else(|| {
            if insertion.is_post_fader() {
                chain.len()
            } else {
                chain
                    .iter()
                    .position(|plugin| plugin.insertion().is_post_fader())
                    .unwrap_or(chain.len())
            }
        })
}

/// Renumber a chain around a gap left free for a plugin about to arrive.
///
/// The one chain edit a client cannot apply as it sends it: the server names a
/// plugin, so there is nothing to insert until it says what it called it, but
/// the *numbering* is the client's to keep straight, and leaving it alone means
/// the new plugin arrives holding a number one of its new neighbours also
/// holds, and the two sort by whichever identifier the server happened to
/// generate. Every existing member is therefore numbered as though it were
/// already there, which is the arrangement the server will state.
///
/// Answers the number the gap has, which is the one the new plugin will carry.
pub fn open_chain_gap<P>(chain: &mut [P], insertion: Insertion, position: u32) -> u32
where
    P: ChainPlugin,
{
    let destination = chain_destination(
        chain,
        insertion,
        usize::try_from(position).unwrap_or(usize::MAX),
    );

    for (index, plugin) in chain.iter_mut().enumerate() {
        let order = if index < destination {
            index
        } else {
            index + 1
        };
        plugin.set_order(order as u32);
    }

    u32::try_from(destination).unwrap_or(u32::MAX)
}

/// Take a plugin out of a chain, leaving the rest numbered as if it had never
/// been there.
///
/// The other half of a move across hosts; see [`attach_plugin`]. Answers the
/// plugin itself, since the chain it is going into is the only thing that still
/// wants it.
pub fn detach_plugin<P>(chain: &mut Vec<P>, plugin_id: PluginId) -> Option<P>
where
    P: ChainPlugin,
{
    let index = chain
        .iter()
        .position(|plugin| plugin.plugin_id() == plugin_id)?;

    let plugin = chain.remove(index);
    renumber_chain(chain);
    Some(plugin)
}

/// Put a plugin into a chain it is not already in, at one of its visible gaps.
///
/// Answers the number it ends up with, which is what a client that opened the
/// gap is expecting it to have.
///
/// Separate from [`place_plugin`] because that one is a *move within* a chain,
/// and has to take an index back when something travels toward the tail of the
/// side it already occupies. Nothing arriving from elsewhere is in the run being
/// counted, so there is no such correction to make; applying it anyway lands
/// the plugin one slot above where it was dropped.
pub fn attach_plugin<P>(
    chain: &mut Vec<P>,
    mut plugin: P,
    insertion: Insertion,
    position: u32,
) -> u32
where
    P: ChainPlugin,
{
    plugin.set_insertion(insertion);

    let destination = chain_destination(
        chain,
        insertion,
        usize::try_from(position).unwrap_or(usize::MAX),
    );

    chain.insert(destination, plugin);
    renumber_chain(chain);
    u32::try_from(destination).unwrap_or(u32::MAX)
}

/// Put a plugin in one of the visible gaps around the fader.
///
/// `position` addresses a gap in the chain before the dragged plugin is
/// removed. Moving an item toward the tail of its current side therefore needs
/// one index taken back after removal.
///
/// Reports whether anything moved, so a move onto the gap a plugin already
/// occupies costs nothing.
pub fn place_plugin<P>(
    chain: &mut Vec<P>,
    plugin_id: PluginId,
    insertion: Insertion,
    position: u32,
) -> bool
where
    P: ChainPlugin,
{
    let Some(source) = chain
        .iter()
        .position(|plugin| plugin.plugin_id() == plugin_id)
    else {
        return false;
    };

    let source_insertion = chain[source].insertion().to_chain();
    let source_position = chain[..source]
        .iter()
        .filter(|plugin| plugin.insertion().to_chain() == source_insertion)
        .count();
    let mut target_position = usize::try_from(position).unwrap_or(usize::MAX);

    if source_insertion == insertion && source_position < target_position {
        target_position = target_position.saturating_sub(1);
    }

    if source_insertion == insertion && source_position == target_position {
        return false;
    }

    let mut plugin = chain.remove(source);
    plugin.set_insertion(insertion);

    let destination = chain_destination(chain, insertion, target_position);

    chain.insert(destination, plugin);
    renumber_chain(chain);
    true
}

impl FromStr for Insertion {
    type Err = ();

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pre" => Ok(Insertion::PreFader),
            "pre-fx" => Ok(Insertion::PreFaderEffects),
            "post" => Ok(Insertion::PostFader),
            "post-fx" => Ok(Insertion::PostFaderEffects),
            // The sentinel is what [`Insertion::short`] writes, so it has to be
            // readable back: a row holding it would otherwise fail the load
            // outright, which is the one thing reserving a sentinel is for.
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
        Ok(Insertion::from_stored(i64::from_column(stmt, index)?))
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::BindValue for Insertion {
    #[inline]
    fn bind_value(&self, stmt: &mut ::sqll::Statement, index: ::sqll::Index) -> ::sqll::Result<()> {
        self.to_stored().bind_value(stmt, index)
    }
}

/// What a lane does with a take that does not fit where the lane feeds.
///
/// A take is a stretch of a recording, and a recording has a width of its own —
/// the width of whatever was tapped when it was made. Where a lane feeds is a
/// strip with a width of its own too, and the two are only the same until
/// something is repointed or a take is copied across.
///
/// **Refusing is the default**, and it is the same answer a take at the wrong
/// sample rate already gets: silence with a reason on the surface beats audio
/// that is quietly wrong. Reading a stereo file into a mono lane does not
/// produce a mono mix of it — the frames are interleaved, so it comes out
/// garbled and at half speed — which is exactly what a refusal is worth having.
///
/// Serialized to the database as an integer via [`sqll::ty::Integer`]: `Refuse`
/// is `0`, which is also the "never written" sentinel every other stored enum
/// here reserves, and the safe behaviour a defaulted row falls back to.
#[derive(Default, Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Fold {
    /// Not played at all, and drawn as refused.
    #[musli(Text, name = "refuse")]
    #[default]
    Refuse,
    /// Summed down or spread across, whichever the two widths call for — the
    /// natural fold, which is what [`ChannelMap::AUTO`] means everywhere else.
    #[musli(Text, name = "natural")]
    Natural,
}

impl Fold {
    /// How this is stored, as an integer; see [`Insertion::to_stored`] for why
    /// it is one conversion rather than one per home.
    #[inline]
    pub const fn to_stored(self) -> i64 {
        match self {
            Fold::Refuse => 0,
            Fold::Natural => 1,
        }
    }

    /// And back. Anything else — the sentinel, and any future or corrupt
    /// discriminant — is the refusal, which is the safe answer.
    #[inline]
    pub const fn from_stored(value: i64) -> Self {
        match value {
            1 => Fold::Natural,
            _ => Fold::Refuse,
        }
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::FromColumn<'_> for Fold {
    type Type = ::sqll::ty::Integer;

    #[inline]
    fn from_column(stmt: &::sqll::Statement, index: ::sqll::ty::Integer) -> ::sqll::Result<Self> {
        Ok(Fold::from_stored(i64::from_column(stmt, index)?))
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::BindValue for Fold {
    #[inline]
    fn bind_value(&self, stmt: &mut ::sqll::Statement, index: ::sqll::Index) -> ::sqll::Result<()> {
        self.to_stored().bind_value(stmt, index)
    }
}

/// What the samples in a recording's file are.
///
/// **livemix writes exactly one of these** — 32-bit float at the graph's own
/// rate, because that is what it captured and there is nothing to decide. This
/// exists for the files it did *not* write: a take imported from somewhere else
/// is whatever the machine that made it produced, and a WAV read as the wrong
/// format is not quietly a bit wrong, it is noise.
///
/// It is also *editable*, which is the part worth explaining. A WAV header says
/// what it holds and is normally believed; a header that lies, or one written by
/// something that rounded a rate, leaves a take that will not play with nothing
/// to do about it. Saying what a file actually is costs one row and is the
/// difference between a recording that is usable and one that is a red bar.
///
/// Serialized to the database as an integer via [`sqll::ty::Integer`]:
/// [`SampleFormat::Float32`] is `0`, which is also the "never written" sentinel
/// every other stored enum here reserves — and here the sentinel and the safe
/// answer are the same thing, since every row livemix ever wrote is a float.
#[derive(Default, Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SampleFormat {
    /// 32-bit float. What livemix records, and what a row nobody has edited is.
    #[musli(Text, name = "float32")]
    #[default]
    Float32,
    /// 16-bit signed integer: the ordinary WAV, and most of what is imported.
    #[musli(Text, name = "int16")]
    Int16,
    /// 24-bit signed integer, packed three bytes to a sample.
    #[musli(Text, name = "int24")]
    Int24,
    /// 32-bit signed integer.
    #[musli(Text, name = "int32")]
    Int32,
}

impl SampleFormat {
    /// Every one of them, for a picker to draw. Exhaustive by construction, so a
    /// format added later is one the surface offers without anybody remembering
    /// to add it.
    pub const ALL: [SampleFormat; 4] = [
        SampleFormat::Float32,
        SampleFormat::Int16,
        SampleFormat::Int24,
        SampleFormat::Int32,
    ];

    /// How many bits one sample is written in.
    ///
    /// What a WAV header carries beside the format, and the only other thing
    /// needed to open one; kept here so the two cannot come to disagree.
    #[inline]
    pub fn bits(self) -> u16 {
        match self {
            SampleFormat::Float32 | SampleFormat::Int32 => 32,
            SampleFormat::Int16 => 16,
            SampleFormat::Int24 => 24,
        }
    }

    /// Whether the samples are floating point rather than integers.
    #[inline]
    pub fn is_float(self) -> bool {
        matches!(self, SampleFormat::Float32)
    }

    /// What one sample divides by to reach the -1..1 a mixer works in.
    ///
    /// One for a float, which is already there. For an integer it is the
    /// magnitude of the most negative value it can hold, which is the *larger*
    /// of the two ends: dividing by the positive maximum instead lets a sample
    /// at the negative rail come out past -1, and what is past -1 is clipping
    /// invented by the reader.
    #[inline]
    pub fn scale(self) -> f32 {
        match self {
            SampleFormat::Float32 => 1.0,
            SampleFormat::Int16 => 32_768.0,
            SampleFormat::Int24 => 8_388_608.0,
            SampleFormat::Int32 => 2_147_483_648.0,
        }
    }

    /// How this is stored, and how it is read back.
    ///
    /// **One conversion**, shared by both homes the value has — the keyed row
    /// it lives in now, and the column it used to be. Two spellings of the same
    /// mapping is how a format written by one path comes back as another.
    #[inline]
    pub fn to_stored(self) -> i64 {
        match self {
            SampleFormat::Float32 => 0,
            SampleFormat::Int16 => 1,
            SampleFormat::Int24 => 2,
            SampleFormat::Int32 => 3,
        }
    }

    /// Anything else — the sentinel, and any future or corrupt discriminant —
    /// is what livemix itself writes.
    #[inline]
    pub fn from_stored(value: i64) -> Self {
        match value {
            1 => SampleFormat::Int16,
            2 => SampleFormat::Int24,
            3 => SampleFormat::Int32,
            _ => SampleFormat::Float32,
        }
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::FromColumn<'_> for SampleFormat {
    type Type = ::sqll::ty::Integer;

    #[inline]
    fn from_column(stmt: &::sqll::Statement, index: ::sqll::ty::Integer) -> ::sqll::Result<Self> {
        Ok(SampleFormat::from_stored(i64::from_column(stmt, index)?))
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::BindValue for SampleFormat {
    #[inline]
    fn bind_value(&self, stmt: &mut ::sqll::Statement, index: ::sqll::Index) -> ::sqll::Result<()> {
        self.to_stored().bind_value(stmt, index)
    }
}

/// Where a lane plays back, when that is not where it taps.
///
/// **A lane taps one place and feeds another.** The tap is where a take is
/// captured from, and by default it is also where the take is heard — which is
/// what makes a take play back through exactly what it was recorded through. A
/// feed overrides the second half of that and nothing of the first: what is
/// recorded is unchanged, and where it is heard moves.
///
/// It exists for the case a lane cannot otherwise express: summing every lane
/// into one aux bus. Without it, the only place a take can be heard is the
/// channel it came off, so a rough monitor mix of ten lanes is ten strips to
/// ride rather than one.
///
/// It *replaces* the tap as a destination rather than adding to it, so there is
/// one answer to where a lane is heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct TrackFeed {
    /// The strip it plays into.
    pub target: TrackTarget,
    /// Where on that strip, read exactly as the tap's own point is.
    pub insertion: Insertion,
}

/// The channel layout of a port or a bus: mono (one channel) or stereo (two).
///
/// A stereo port is backed by two PipeWire ports behind a single fader, and is
/// patched and routed a channel at a time. A bus's layout is the width its
/// routes fold through by default (see [`ChannelMap`]): a mono bus sums a
/// stereo source on the way through, a stereo bus keeps both channels apart.
///
/// Serialized to the database as an integer via [`sqll::ty::Integer`]: the
/// `Unknown` sentinel is encoded as `0`, `Mono` as `1` and `Stereo` as `2`.
/// Both `Unknown` and `Mono` are one channel at runtime (see
/// [`Kind::channels`]), so a defaulted or unrecognized value falls back to the
/// safe mono default.
#[derive(Default, Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// Unknown/unspecified; encoded as `0` and treated as mono.
    #[musli(Text, name = "unknown")]
    Unknown,
    /// A single channel.
    #[default]
    #[musli(Text, name = "mono")]
    Mono,
    /// Two channels, left and right.
    #[musli(Text, name = "stereo")]
    Stereo,
}

impl Kind {
    /// The number of channels in this layout.
    ///
    /// The `Unknown` sentinel counts as one channel, matching the default
    /// applied to existing rows.
    #[inline]
    pub fn channels(self) -> usize {
        match self {
            Kind::Stereo => 2,
            _ => 1,
        }
    }

    /// Whether this layout has more than one channel.
    #[inline]
    pub fn is_stereo(self) -> bool {
        matches!(self, Kind::Stereo)
    }

    /// A short, stable string for the layout.
    #[inline]
    pub fn short(self) -> &'static str {
        match self {
            Kind::Unknown => "unknown",
            Kind::Mono => "mono",
            Kind::Stereo => "stereo",
        }
    }

    /// How this is stored, as an integer; see [`Insertion::to_stored`] for why
    /// it is one conversion rather than one per home.
    #[inline]
    pub const fn to_stored(self) -> i64 {
        match self {
            Kind::Unknown => 0,
            Kind::Mono => 1,
            Kind::Stereo => 2,
        }
    }

    /// And back. A future or corrupt discriminant decodes to the mono-behaving
    /// sentinel rather than failing the load.
    #[inline]
    pub const fn from_stored(value: i64) -> Self {
        match value {
            1 => Kind::Mono,
            2 => Kind::Stereo,
            _ => Kind::Unknown,
        }
    }
}

impl fmt::Display for Kind {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.short())
    }
}

impl FromStr for Kind {
    type Err = ();

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "mono" => Ok(Kind::Mono),
            "stereo" => Ok(Kind::Stereo),
            "unknown" => Ok(Kind::Unknown),
            _ => Err(()),
        }
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::FromColumn<'_> for Kind {
    type Type = ::sqll::ty::Integer;

    #[inline]
    fn from_column(stmt: &::sqll::Statement, index: ::sqll::ty::Integer) -> ::sqll::Result<Self> {
        Ok(Kind::from_stored(i64::from_column(stmt, index)?))
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::BindValue for Kind {
    #[inline]
    fn bind_value(&self, stmt: &mut ::sqll::Statement, index: ::sqll::Index) -> ::sqll::Result<()> {
        self.to_stored().bind_value(stmt, index)
    }
}

/// What a port carries: blocks of samples, or a sequence of MIDI events.
///
/// **Decided when the port is made, and never afterwards.** Widening a mono port
/// to stereo adds a graph port beside the one that is there; changing what a
/// port *carries* would renegotiate a format under a running graph and take
/// every route through the port with it, so there is deliberately no request
/// that sets this. It rides on [`AddPortRequest`] and on nothing else, and the
/// honest gesture for changing one's mind is removing the port and making
/// another.
///
/// [`Kind`] is the other half of what a port is, and the two are not
/// independent: a sequence has no channel layout, so a MIDI port is always
/// [`Kind::Mono`] and nothing reads it. The sixteen channels inside a MIDI
/// stream are a property of the *events*, not of the port carrying them, which
/// is why they are not a layout here.
///
/// Serialized to the database as an integer via [`sqll::ty::Integer`], with
/// `Audio` as the zero: a row written before ports had a signal reads back as
/// the audio port it has always been, and so does a value from a build that
/// knows a signal this one does not.
#[derive(Default, Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Signal {
    /// Blocks of `f32` samples, at the graph's rate.
    #[default]
    #[musli(Text, name = "audio")]
    Audio,
    /// A sequence of MIDI events, timestamped within the cycle that carries
    /// them.
    #[musli(Text, name = "midi")]
    Midi,
}

impl Signal {
    /// Whether this is a MIDI signal.
    ///
    /// The question is asked far more often than its opposite — every phase of
    /// a cycle asks it once — so it is the one spelled out.
    #[inline]
    pub fn is_midi(self) -> bool {
        matches!(self, Signal::Midi)
    }

    /// A short, stable string for the signal.
    #[inline]
    pub fn short(self) -> &'static str {
        match self {
            Signal::Audio => "audio",
            Signal::Midi => "midi",
        }
    }

    /// How this is stored, as an integer; see [`Insertion::to_stored`] for why
    /// it is one conversion rather than one per home.
    #[inline]
    pub const fn to_stored(self) -> i64 {
        match self {
            Signal::Audio => 0,
            Signal::Midi => 1,
        }
    }

    /// And back. A future or corrupt discriminant decodes to audio rather than
    /// failing the load, which is the same answer an unwritten column gives.
    #[inline]
    pub const fn from_stored(value: i64) -> Self {
        match value {
            1 => Signal::Midi,
            _ => Signal::Audio,
        }
    }
}

impl fmt::Display for Signal {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.short())
    }
}

impl FromStr for Signal {
    type Err = ();

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "audio" => Ok(Signal::Audio),
            "midi" => Ok(Signal::Midi),
            _ => Err(()),
        }
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::FromColumn<'_> for Signal {
    type Type = ::sqll::ty::Integer;

    #[inline]
    fn from_column(stmt: &::sqll::Statement, index: ::sqll::ty::Integer) -> ::sqll::Result<Self> {
        Ok(Signal::from_stored(i64::from_column(stmt, index)?))
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::BindValue for Signal {
    #[inline]
    fn bind_value(&self, stmt: &mut ::sqll::Statement, index: ::sqll::Index) -> ::sqll::Result<()> {
        self.to_stored().bind_value(stmt, index)
    }
}

/// Whether a strip draws a MIDI meter beside its audio one.
///
/// **A setting rather than a deduction**, because the deduction on its own is
/// not enough to be worth having. `Crossing::of` in the routing matrix voids any
/// pairing whose two ends carry different signals, so nothing that is routed can
/// ever make a channel carry MIDI that its own [`Signal`] did not already say it
/// carried: an automatic rule reading what is fed into a bus is dead code that
/// reads as live. See `routing::a_midi_source_and_an_audio_bus_do_not_join`,
/// which is what proves it rather than this comment.
///
/// So [`MidiMeter::Auto`] is that deduction, and the two beside it are what the
/// setting is for: a hand saying a channel carries messages when nothing livemix
/// can see says so, or saying it does not when the signal says it does.
///
/// Serialized to the database as an integer via [`sqll::ty::Integer`], with
/// `Auto` as the zero, so a row written before this existed reads back as the
/// behaviour it had then.
#[derive(Default, Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MidiMeter {
    /// Draw one when the channel's own [`Signal`] is [`Signal::Midi`].
    #[default]
    #[musli(Text, name = "auto")]
    Auto,
    /// Draw one whatever the channel carries.
    #[musli(Text, name = "on")]
    On,
    /// Draw none, even on a channel that carries nothing else.
    #[musli(Text, name = "off")]
    Off,
}

impl MidiMeter {
    /// Whether a channel carrying `signal` draws a MIDI meter under this
    /// setting.
    ///
    /// The whole of the rule, in the one place every view asking the question
    /// reads it: a strip, a matrix row and a control all draw the same channel,
    /// and three copies of a three-armed match is how two of them come to
    /// disagree.
    #[inline]
    pub fn draws(self, signal: Signal) -> bool {
        match self {
            MidiMeter::Auto => signal.is_midi(),
            MidiMeter::On => true,
            MidiMeter::Off => false,
        }
    }

    /// A short, stable string for the setting.
    #[inline]
    pub fn short(self) -> &'static str {
        match self {
            MidiMeter::Auto => "auto",
            MidiMeter::On => "on",
            MidiMeter::Off => "off",
        }
    }

    /// How this is stored, as an integer; see [`Insertion::to_stored`] for why
    /// it is one conversion rather than one per home.
    #[inline]
    pub const fn to_stored(self) -> i64 {
        match self {
            MidiMeter::Auto => 0,
            MidiMeter::On => 1,
            MidiMeter::Off => 2,
        }
    }

    /// And back. A future or corrupt discriminant decodes to `Auto` rather than
    /// failing the load, which is the same answer an unwritten column gives.
    #[inline]
    pub const fn from_stored(value: i64) -> Self {
        match value {
            1 => MidiMeter::On,
            2 => MidiMeter::Off,
            _ => MidiMeter::Auto,
        }
    }
}

impl fmt::Display for MidiMeter {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.short())
    }
}

impl FromStr for MidiMeter {
    type Err = ();

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "auto" => Ok(MidiMeter::Auto),
            "on" => Ok(MidiMeter::On),
            "off" => Ok(MidiMeter::Off),
            _ => Err(()),
        }
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::FromColumn<'_> for MidiMeter {
    type Type = ::sqll::ty::Integer;

    #[inline]
    fn from_column(stmt: &::sqll::Statement, index: ::sqll::ty::Integer) -> ::sqll::Result<Self> {
        Ok(MidiMeter::from_stored(i64::from_column(stmt, index)?))
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::BindValue for MidiMeter {
    #[inline]
    fn bind_value(&self, stmt: &mut ::sqll::Statement, index: ::sqll::Index) -> ::sqll::Result<()> {
        self.to_stored().bind_value(stmt, index)
    }
}

/// The largest channel layout a port or bus can have.
pub const MAX_CHANNELS: usize = 2;

/// Which of a port's channels are inverted, one bit each.
///
/// Polarity inversion is multiplication by −1: broadband, and free. It is the
/// first thing reached for when two microphones on one source disagree about
/// which way is up (a snare mic above the drum against one below it, a cabinet
/// mic against a DI), because summing those cancels the fundamental and the
/// source goes thin. It is *not* phase alignment, which is a matter of arrival
/// time and wants the delay in `plugins::align` instead; flipping is what is
/// tried first because it costs nothing.
///
/// Per channel rather than per port, because the two sides of a stereo pair can
/// arrive from different preamps and only one of them be wrong, which is the
/// case that vanishes when the pair is summed to mono.
///
/// Serialized to the database as an integer via [`sqll::ty::Integer`]. Zero is
/// [`Polarity::FLAT`], every channel as it arrived, which is what an unwritten
/// column and an unrecognized value both decode to: a port whose polarity could
/// not be read passes its signal through rather than inverting an unknown part
/// of it.
#[derive(Default, Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, Hash)]
#[musli(transparent)]
pub struct Polarity(u32);

impl Polarity {
    /// Every channel as it arrived.
    pub const FLAT: Self = Self(0);

    /// Construct from the raw bit representation.
    #[inline]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    /// The raw bit representation.
    #[inline]
    pub const fn to_bits(self) -> u32 {
        self.0
    }

    /// Whether nothing is inverted.
    #[inline]
    pub const fn is_flat(self) -> bool {
        self.0 == 0
    }

    /// Whether `channel` is inverted.
    ///
    /// A channel beyond what a layout can have is never inverted, so narrowing a
    /// port to mono leaves the rest of the set intact and widening it again puts
    /// back what was chosen.
    #[inline]
    pub const fn inverted(self, channel: usize) -> bool {
        match Self::bit(channel) {
            Some(bit) => self.0 & bit != 0,
            None => false,
        }
    }

    /// This set with `channel` inverted or restored.
    #[inline]
    pub const fn with(self, channel: usize, inverted: bool) -> Self {
        let Some(bit) = Self::bit(channel) else {
            return self;
        };

        if inverted {
            Self(self.0 | bit)
        } else {
            Self(self.0 & !bit)
        }
    }

    /// The gain `channel` is multiplied by: unity, or its negation.
    ///
    /// A gain rather than a flag because that is what the audio thread wants:
    /// it rides with the trim and the balance at the head of the strip, and a
    /// sign folded into a gain is a multiply that was happening anyway rather
    /// than a branch per channel.
    #[inline]
    pub fn gain(self, channel: usize) -> f32 {
        if self.inverted(channel) { -1.0 } else { 1.0 }
    }

    /// The bit holding `channel`, if it is one a layout can actually have.
    #[inline]
    const fn bit(channel: usize) -> Option<u32> {
        if channel >= MAX_CHANNELS {
            return None;
        }

        Some(1 << channel)
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::FromColumn<'_> for Polarity {
    type Type = ::sqll::ty::Integer;

    #[inline]
    fn from_column(stmt: &::sqll::Statement, index: ::sqll::ty::Integer) -> ::sqll::Result<Self> {
        let value = i64::from_column(stmt, index)?;
        // A value that does not fit is a corrupt row rather than a reason to
        // fail the load; it decodes to inverting nothing.
        Ok(Self(u32::try_from(value).unwrap_or(0)))
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::BindValue for Polarity {
    #[inline]
    fn bind_value(&self, stmt: &mut ::sqll::Statement, index: ::sqll::Index) -> ::sqll::Result<()> {
        i64::from(self.0).bind_value(stmt, index)
    }
}

/// Marks a [`ChannelMap`] as deliberately chosen, so that a map with no
/// assignments at all reads as silence rather than as [`ChannelMap::AUTO`].
const CHANNEL_MAP_EXPLICIT: u16 = 1 << 15;

/// Which channels of one side of a route feed which channels of the other.
///
/// A bus is routed a side at a time: an input link maps a source port's
/// channels onto the bus's, and an output link maps the bus's onto a
/// destination port's. Either way it is a small matrix, every channel on the
/// near side can contribute to every channel on the far side, and a far-side
/// channel sums whatever is mapped onto it. That covers the obvious cases and
/// some useful ones besides, a diagonal keeps a stereo signal intact, a filled
/// row duplicates a mono signal across both sides, a filled column sums a
/// stereo signal down to mono, and a single cell hard-pans a signal to one
/// side.
///
/// Serialized to the database as an integer via [`sqll::ty::Integer`]. Zero is
/// [`ChannelMap::AUTO`]: the map is unset and the natural fold for whatever
/// layouts are in play applies (see [`ChannelMap::fold`]). Any other value
/// carries [`CHANNEL_MAP_EXPLICIT`] alongside its assignment bits, so unticking
/// every cell is a choice the route keeps rather than a silent return to
/// `AUTO`.
#[derive(Default, Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, Hash)]
#[musli(transparent)]
pub struct ChannelMap(u16);

impl ChannelMap {
    /// The unset map: each pairing of layouts gets its natural fold.
    pub const AUTO: Self = Self(0);

    /// The map that assigns nothing, leaving a route silent. Distinct from
    /// [`ChannelMap::AUTO`], which is merely unset.
    pub const NONE: Self = Self(CHANNEL_MAP_EXPLICIT);

    /// Construct a map from its raw bit representation.
    #[inline]
    pub const fn from_bits(bits: u16) -> Self {
        Self(bits)
    }

    /// The raw bit representation of the map.
    #[inline]
    pub const fn to_bits(self) -> u16 {
        self.0
    }

    /// Whether the map is unset, and so follows [`ChannelMap::fold`].
    #[inline]
    pub const fn is_auto(self) -> bool {
        self.0 & CHANNEL_MAP_EXPLICIT == 0
    }

    /// Whether source channel `from` feeds bus channel `to`.
    ///
    /// Assignments to channels beyond the layouts in play are simply not
    /// reported, so narrowing a port leaves the rest of an explicit map intact.
    #[inline]
    pub const fn get(self, from: usize, to: usize) -> bool {
        match Self::bit(from, to) {
            Some(bit) => self.0 & bit != 0,
            None => false,
        }
    }

    /// This map with the `from` -> `to` assignment set or cleared.
    ///
    /// The result is always explicit, so clearing the last assignment leaves
    /// the route silent rather than reverting it to the automatic fold.
    #[inline]
    pub const fn with(self, from: usize, to: usize, on: bool) -> Self {
        let Some(bit) = Self::bit(from, to) else {
            return self;
        };

        let bits = if on { self.0 | bit } else { self.0 & !bit };

        Self(bits | CHANNEL_MAP_EXPLICIT)
    }

    /// The map actually in effect for a route from a `from`-channel source into
    /// a `to`-channel bus, resolving [`ChannelMap::AUTO`] to the natural fold.
    #[inline]
    pub const fn resolve(self, from: usize, to: usize) -> Self {
        if self.is_auto() {
            Self::fold(from, to)
        } else {
            self
        }
    }

    /// The natural fold between two layouts.
    ///
    /// A mono source is duplicated across every destination channel, a wider
    /// source is summed into a narrower destination, and equal widths map
    /// channel for channel. This is the whole of the routing behaviour before a
    /// map is set on a link, on either side of a bus.
    pub const fn fold(from: usize, to: usize) -> Self {
        let mut bits = 0u16;
        let mut f = 0;

        while f < from && f < MAX_CHANNELS {
            let mut t = 0;

            while t < to && t < MAX_CHANNELS {
                // A mono source reaches every destination channel; a wider one
                // is summed down when the destination is mono; otherwise the
                // channels line up one to one.
                let mapped = if from == 1 || to == 1 { true } else { f == t };

                if mapped && let Some(bit) = Self::bit(f, t) {
                    bits |= bit;
                }

                t += 1;
            }

            f += 1;
        }

        Self(bits)
    }

    /// Whether the map assigns nothing at all within the given layouts, so that
    /// a route carrying it is silent.
    pub const fn is_empty(self, from: usize, to: usize) -> bool {
        let mut f = 0;

        while f < from {
            let mut t = 0;

            while t < to {
                if self.get(f, t) {
                    return false;
                }

                t += 1;
            }

            f += 1;
        }

        true
    }

    /// The bit holding the `from` -> `to` assignment, if both are channels a
    /// layout can actually have.
    #[inline]
    const fn bit(from: usize, to: usize) -> Option<u16> {
        if from >= MAX_CHANNELS || to >= MAX_CHANNELS {
            return None;
        }

        Some(1 << (from * MAX_CHANNELS + to))
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::FromColumn<'_> for ChannelMap {
    type Type = ::sqll::ty::Integer;

    #[inline]
    fn from_column(stmt: &::sqll::Statement, index: ::sqll::ty::Integer) -> ::sqll::Result<Self> {
        let value = i64::from_column(stmt, index)?;
        // A value that does not fit is a corrupt row rather than a reason to
        // fail the load; it decodes to the automatic map.
        Ok(Self(u16::try_from(value).unwrap_or(0)))
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::BindValue for ChannelMap {
    #[inline]
    fn bind_value(&self, stmt: &mut ::sqll::Statement, index: ::sqll::Index) -> ::sqll::Result<()> {
        i64::from(self.0).bind_value(stmt, index)
    }
}

/// Everything one target's meters read: a level per channel, and how hard it
/// was last played.
///
/// A mono target only ever reports `left`; a stereo target reports both, in the
/// order the channels are laid out on the port or bus. Kept as fixed fields
/// rather than a vector so the per-frame meter broadcast stays a flat,
/// allocation free copy.
///
/// **The audio pair is one atomic store and the MIDI reading is a second**;
/// see `shared::AtomicMeter`. They are read a frame apart from the audio
/// thread's point of view and drawn as separate bars, so a reader landing
/// between the two stores gets a band one frame out of step with the level
/// beside it -- which is invisible at sixty frames a second, and is what a
/// third reading costs against a second cell and a second list carrying one
/// float.
#[derive(Debug, Default, Encode, Decode, Clone, Copy, PartialEq)]
#[musli(Binary, packed)]
pub struct MeterLevels {
    /// The level of the first (left, or mono) channel.
    pub left: f32,
    /// The level of the second (right) channel; zero for a mono target.
    pub right: f32,
    /// **How hard the last MIDI event on this target was played**, on the same
    /// `0.0..=1.0` encoding the two channels use, and beside them rather than
    /// among them: a channel may carry samples *and* be played into, so this is
    /// a third reading rather than a third channel.
    ///
    /// Zero means nothing has arrived (or that what did has fallen back to the
    /// floor), which is why the mixer only ever writes a value strictly greater
    /// than zero: a message with no velocity reads as full rather than as
    /// silence. See `mixer::Analysis::mark_event`.
    ///
    /// `default` so that a build reading a frame from one that had no such
    /// reading gets the zero that means "nothing arrived", which is what such a
    /// build was in fact saying.
    #[musli(default)]
    pub midi: f32,
}

impl MeterLevels {
    /// Levels for a single-channel target.
    #[inline]
    pub const fn mono(level: f32) -> Self {
        Self {
            left: level,
            right: 0.0,
            midi: 0.0,
        }
    }

    /// The level of `channel`, or zero if the target has no such channel.
    #[inline]
    pub fn channel(self, channel: usize) -> f32 {
        match channel {
            0 => self.left,
            1 => self.right,
            _ => 0.0,
        }
    }

    /// The loudest channel, for displays that show a single bar.
    #[inline]
    pub fn peak(self) -> f32 {
        self.left.max(self.right)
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

            /// Get the channel as a string used when writing as a pipewire
            /// property.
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

/// The pair of colours a port or a bus is drawn with: the band behind its name,
/// and the colour that name is written in.
///
/// They are one value because they only mean anything together, a caller that
/// sets one and forgets the other leaves a name in the inherited colour on a
/// band chosen to contrast with something else. Every layer that carries a
/// colour carries the pair.
///
/// [`Color::EMPTY`] means "not chosen" for either half, which is where both
/// start: see [`Style::port_style`] for what that draws as.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Style {
    /// The band behind the name.
    pub color: Color,
    /// The colour the name is written in.
    pub text_color: Color,
}

impl Style {
    /// A style with neither half chosen.
    pub const EMPTY: Style = Style::new(Color::EMPTY, Color::EMPTY);

    #[inline]
    pub const fn new(color: Color, text_color: Color) -> Self {
        Self { color, text_color }
    }

    /// The custom properties a port or a bus is drawn with.
    ///
    /// A half that was never chosen falls back rather than painting: the band
    /// goes transparent, and the name, along with any glyph beside it, keeps
    /// whatever colour it would otherwise have had.
    #[inline]
    pub fn port_style(self) -> PortStyle {
        PortStyle(self)
    }

    /// The custom properties an icon is drawn with.
    #[inline]
    pub fn icon_style(self) -> IconStyle {
        IconStyle(self)
    }

    /// Apply one half of the pair from a stored configuration value, reporting
    /// whether it changed anything.
    ///
    /// A field that is not one of the two is not this type's to store, and
    /// reports no change, so a caller can hand the whole match arm over.
    pub fn set_config(&mut self, field: ConfigField, value: &Value) -> bool {
        let target = match field {
            ConfigField::Color => &mut self.color,
            ConfigField::TextColor => &mut self.text_color,
            _ => return false,
        };

        // A colour is stored as the text it prints as, which is exactly what
        // `Color`'s own `Text` decoder reads; one that will not parse leaves
        // what is there, like any other value of the wrong shape.
        match value.decode::<Color>() {
            Some(color) if color != *target => {
                *target = color;
                true
            }
            _ => false,
        }
    }

    /// **One colour strategy for everything on the desk that has one.**
    ///
    /// A band and its ink, from a number. What varies is the *hue* and nothing
    /// else: the saturation and the lightness are the same for every one of
    /// them, so a desk of ten strips reads as a set somebody chose rather than
    /// as ten colours that happened. That is the whole of the rule, and it is
    /// here rather than at each of the three places that make something
    /// coloured, because three copies of it is three palettes.
    ///
    /// **From a seed rather than from a source of randomness**, because every
    /// caller already has one: an identifier that is a random `u64` to begin
    /// with, or, for the channels a fresh desk ships with, which of the four it
    /// is. Hues are stepped by the golden angle, which is what keeps a *run* of
    /// them apart: consecutive seeds land two thirds of the way around the
    /// wheel from one another, and no small number of them clusters.
    ///
    /// Started from the blue livemix has always drawn its first channel in, so a
    /// desk out of the box looks like the one it used to be.
    pub fn seeded(seed: u64) -> Style {
        // The golden angle, as a turn rather than as degrees: the fraction
        // whose multiples are the furthest thing from repeating.
        const GOLDEN: f64 = 0.618_033_988_749_895;
        const FIRST: f64 = 199.0 / 360.0;

        // Multiplied in the fraction and wrapped there, since a `u64` seed is
        // as often as not an identifier with every bit set: taking the product
        // modulo one is the whole of what the hue is.
        let turn = (FIRST + (seed as f64) * GOLDEN).fract();
        Style::of_hue(turn as f32 * 360.0)
    }

    /// The band of one hue, at the saturation and lightness the desk draws
    /// every colour it chooses at, with the ink that reads on it.
    ///
    /// Light and not very dark: a band carries a name written over it, and one
    /// ink for all of them is what keeps a run of strips reading as one desk.
    /// See [`Style::INK`].
    pub fn of_hue(hue: f32) -> Style {
        /// How much colour is in a band. High enough that two neighbouring hues
        /// are told apart at a glance, short of the point where a run of them
        /// starts to glare.
        const SATURATION: f32 = 0.72;
        /// How light. Chosen against the ink rather than for its own sake: dark
        /// text on this is legible at the size a strip's name is written.
        const LIGHTNESS: f32 = 0.68;

        Style::new(Color::of_hsl(hue, SATURATION, LIGHTNESS), Style::INK)
    }

    /// What a name is written in on a band the desk chose.
    ///
    /// One colour for all of them: every band [`Style::of_hue`] makes is light,
    /// so the name has to be dark on every one of them, and an ink that followed
    /// the band would be a value per strip saying the same thing.
    pub const INK: Color = Color::new(0x10, 0x14, 0x18, 0xff);

    /// One half of the pair in the form it is stored in.
    pub fn config(&self, field: ConfigField) -> Option<String> {
        let color = match field {
            ConfigField::Color => self.color,
            ConfigField::TextColor => self.text_color,
            _ => return None,
        };

        Some(color.to_string())
    }
}

/// A [`Style`] in the form a port element is drawn from: the custom properties
/// the stylesheet reads, rather than the pair of colours themselves. Built by
/// [`Style::port_style`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PortStyle(Style);

/// Written out rather than only converted, because a caller with something else
/// to say in the same `style` attribute (which column a matrix cell stands in,
/// how far it spans) has to be able to put the two together.
impl fmt::Display for PortStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Style { color, text_color } = self.0;

        // A colour that was never chosen is left unsaid rather than stated as a
        // neutral one, so what an unstyled band looks like is the stylesheet's
        // `var()` fallback to decide.
        if color != Color::EMPTY {
            write!(f, "--port-color: {color};")?;
        }

        if text_color != Color::EMPTY {
            write!(f, " --port-text-color: {text_color};")?;
        }

        Ok(())
    }
}

#[cfg(feature = "yew")]
impl IntoPropValue<Option<IString>> for PortStyle {
    #[inline]
    fn into_prop_value(self) -> Option<IString> {
        Some(self.into_prop_value())
    }
}

#[cfg(feature = "yew")]
impl IntoPropValue<IString> for PortStyle {
    #[inline]
    fn into_prop_value(self) -> IString {
        self.to_string().into()
    }
}

/// A [`Style`] in the form a port element is drawn from: the custom properties
/// the stylesheet reads, rather than the pair of colours themselves. Built by
/// [`Style::port_style`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IconStyle(Style);

/// Written out rather than only converted, for the reason [`PortStyle`]'s is: a
/// caller with something else to say in the same `style` attribute has to be
/// able to put the two together. It was `IntoPropValue` alone, which is the same
/// string reachable from exactly one kind of call site.
impl fmt::Display for IconStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Style { text_color, .. } = self.0;

        // Unlike a port's band, an unchosen icon colour is *said* — as
        // `currentColor`, the glyph taking the colour of whatever is written
        // beside it. Custom properties inherit, so a glyph inside something that
        // set one would otherwise be drawn in a colour chosen for its container
        // rather than for it.
        if text_color != Color::EMPTY {
            write!(f, "--icon-color: {text_color};")
        } else {
            write!(f, "--icon-color: currentColor;")
        }
    }
}

#[cfg(feature = "yew")]
impl IntoPropValue<Option<IString>> for IconStyle {
    #[inline]
    fn into_prop_value(self) -> Option<IString> {
        Some(self.into_prop_value())
    }
}

#[cfg(feature = "yew")]
impl IntoPropValue<IString> for IconStyle {
    #[inline]
    fn into_prop_value(self) -> IString {
        self.to_string().into()
    }
}

/// A RGBA color.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Color(u32);

impl Color {
    /// The colour of something that has never been given one. Distinct from an
    /// opaque black a user might pick, so a port that has been deliberately
    /// coloured black still renders as such.
    pub const EMPTY: Color = Color::new(0, 0, 0, 0);

    #[inline]
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self((r as u32) | (g as u32) << 8 | (b as u32) << 16 | (a as u32) << 24)
    }

    /// Returns the red component of the color.
    // The shift by zero is the first row of a table: four accessors that differ
    // only in their offset are read down, and dropping this one's would leave
    // the odd one out to be worked out rather than seen.
    #[allow(clippy::identity_op)]
    #[inline]
    pub fn red(&self) -> u8 {
        (self.0 >> 0) as u8
    }

    /// Returns the green component of the color.
    #[inline]
    pub fn green(&self) -> u8 {
        (self.0 >> 8) as u8
    }

    /// Returns the blue component of the color.
    #[inline]
    pub fn blue(&self) -> u8 {
        (self.0 >> 16) as u8
    }

    /// Returns the alpha component of the color.
    #[inline]
    pub fn alpha(&self) -> u8 {
        (self.0 >> 24) as u8
    }

    /// One colour from a hue in degrees, and a saturation and lightness in
    /// `0..=1`.
    ///
    /// Opaque, because everything the desk colours is a band behind something:
    /// there is nothing here for a colour to be transparent *against*. Values
    /// outside their ranges are wrapped (the hue) or clamped (the other two),
    /// so a caller doing arithmetic on a hue does not have to say `% 360.0`.
    pub fn of_hsl(hue: f32, saturation: f32, lightness: f32) -> Self {
        let hue = hue.rem_euclid(360.0);
        let saturation = saturation.clamp(0.0, 1.0);
        let lightness = lightness.clamp(0.0, 1.0);

        // The usual reading of HSL: a chroma decided by how far the lightness is
        // from either end, a middle value that places it in the sixth of the
        // wheel the hue falls in, and a lift that carries the whole triple to
        // the lightness asked for.
        let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
        let sixth = hue / 60.0;
        let middle = chroma * (1.0 - (sixth % 2.0 - 1.0).abs());
        let lift = lightness - chroma / 2.0;

        let (r, g, b) = match sixth as u32 {
            0 => (chroma, middle, 0.0),
            1 => (middle, chroma, 0.0),
            2 => (0.0, chroma, middle),
            3 => (0.0, middle, chroma),
            4 => (middle, 0.0, chroma),
            // Five, and six only where the hue landed exactly on the wrap.
            _ => (chroma, 0.0, middle),
        };

        let byte = |v: f32| ((v + lift) * 255.0).round().clamp(0.0, 255.0) as u8;

        Color::new(byte(r), byte(g), byte(b), 0xff)
    }

    /// Get the luminance of the color.
    pub fn luminance(&self) -> u8 {
        let v = (0.2126f32 * (self.red() as f32)
            + 0.7152f32 * (self.green() as f32)
            + 0.0722f32 * (self.blue() as f32))
            .round();

        v.clamp(0.0, 255.0) as u8
    }
}

impl Default for Color {
    #[inline]
    fn default() -> Self {
        Self::EMPTY
    }
}

impl FromStr for Color {
    type Err = ParseColorError;

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let Some(rest) = s.strip_prefix('#') else {
            return Err(ParseColorError);
        };

        // Parse hex color codes like rgb, rrggbb, rrggbbaa that is compatible
        // with css and pack them into a u32.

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

mod protocol;
pub use self::protocol::*;

#[cfg(test)]
mod tests {
    use core::str::FromStr;

    use super::{
        AddGraphLinkRequest, BusId, Channel, ChannelMap, Color, ConfigField,
        DEFAULT_SPECTRUM_BANDS, DcaId, Direction, GraphLinkId, GraphLinkUpdatedEvent, HealthEvent,
        Insertion, MAX_CHANNELS, MixId, PEAK_BUCKET, PEAK_LEVELS, ParseRawIdError, PluginId,
        PortId, RawId, Rule, SessionId, SessionItem, Signal, StateEvent, Style, SurfaceId,
        ValueExt, WindowId, peak_bucket, peak_level, spectrum_band, value_from_json,
    };

    /// **The colour rule, which is one rule.**
    ///
    /// Everything the desk colours for somebody -- a port it makes, a controller
    /// somebody adds, the four channels it ships with -- comes through here, so
    /// what this holds to is the thing that makes a desk read as a set: the hue
    /// is the only part that moves.
    #[test]
    fn a_seeded_colour_varies_only_in_its_hue() {
        // The saturation and the lightness of a colour, read back off it the way
        // `of_hsl` put them in.
        fn hsl(color: Color) -> (f32, f32) {
            let (r, g, b) = (
                color.red() as f32 / 255.0,
                color.green() as f32 / 255.0,
                color.blue() as f32 / 255.0,
            );

            let max = r.max(g).max(b);
            let min = r.min(g).min(b);

            let lightness = (max + min) / 2.0;
            let chroma = max - min;

            let saturation = match chroma == 0.0 {
                true => 0.0,
                false => chroma / (1.0 - (2.0 * lightness - 1.0).abs()),
            };

            (saturation, lightness)
        }

        let styles = (0..16).map(Style::seeded).collect::<Vec<_>>();

        for style in &styles {
            let (saturation, lightness) = hsl(style.color);

            assert!((saturation - 0.72).abs() < 0.01, "{saturation}");
            assert!((lightness - 0.68).abs() < 0.01, "{lightness}");

            // One ink on all of them, and it is opaque: a band with a
            // transparent name on it is a strip nobody can read.
            assert_eq!(style.text_color, Style::INK);
            assert_eq!(style.color.alpha(), 0xff);
        }

        // **And no two of a run land on the same colour**, which is what the
        // golden step is for and the whole reason four channels are not one
        // colour four times.
        for (i, a) in styles.iter().enumerate() {
            for b in &styles[i + 1..] {
                assert_ne!(a.color, b.color);
            }
        }
    }

    /// The wheel's six sectors, each read back as the colour it names. A hue
    /// past the end wraps rather than clamping, which is what lets a caller step
    /// a hue without saying `% 360.0` every time.
    #[test]
    fn a_hue_names_its_own_sector() {
        let hue = |h: f32| Color::of_hsl(h, 1.0, 0.5);

        assert_eq!(hue(0.0), Color::new(0xff, 0x00, 0x00, 0xff));
        assert_eq!(hue(120.0), Color::new(0x00, 0xff, 0x00, 0xff));
        assert_eq!(hue(240.0), Color::new(0x00, 0x00, 0xff, 0xff));
        assert_eq!(hue(360.0), hue(0.0));
        assert_eq!(hue(-120.0), hue(240.0));

        // No colour at all is a grey at whatever lightness was asked for,
        // whichever hue it was asked with.
        assert_eq!(
            Color::of_hsl(200.0, 0.0, 0.5),
            Color::new(0x80, 0x80, 0x80, 0xff)
        );
    }

    /// **A sendable thing is its row, and the row is read back the one way.**
    ///
    /// What may be handed to another session is decided by asking this of a key
    /// (`SessionItem::of`), so a spelling that did not survive the round trip
    /// would be a mixer the server stored under a key nothing reads back — or,
    /// worse, a `layout` accepted as one because the question was asked of the
    /// text instead.
    #[test]
    fn a_sendable_item_round_trips_through_its_key() {
        let mix = SessionItem::Mix {
            id: MixId::new(0x1f),
        };
        let surface = SessionItem::Surface {
            id: SurfaceId::new(0x2f),
        };

        assert_eq!(mix.key().to_string(), "mix[0x1f]");
        assert_eq!(surface.key().to_string(), "surface[0x2f]");
        assert_eq!(SessionItem::of(&mix.key()), Some(mix));
        assert_eq!(SessionItem::of(&surface.key()), Some(surface));

        // And nothing else a session stores answers here: the room's own rows
        // arrive by the same door and mean nothing anywhere but where they are.
        for key in [
            ConfigField::Layout.key(),
            ConfigField::Window.key(),
            "window[0x1f]".parse().unwrap(),
            "dock.left".parse().unwrap(),
            "mix[0x1f].gain".parse().unwrap(),
        ] {
            assert_eq!(SessionItem::of(&key), None, "{key}");
        }
    }

    /// A redrawn item is the same kind of thing under a name of its own, which
    /// is what a copy lands as where the identifier it asked for is taken.
    #[cfg(feature = "rand")]
    #[test]
    fn a_redrawn_item_keeps_its_kind_and_changes_its_name() {
        let mix = SessionItem::Mix {
            id: MixId::new(0x1f),
        };

        let next = mix.redrawn();

        assert!(matches!(next, SessionItem::Mix { .. }));
        assert_ne!(next, mix);
        assert!(!next.is_empty());
    }

    /// A source that has not started yet is reported, but it is not a fault.
    ///
    /// A link is silent by construction until both of its ends have run a cycle,
    /// so `input_inactive` moves every time anything begins to play. In the
    /// total it coloured the tray and the status badge for a rolling minute
    /// afterwards — a warning that has to be ignored to be used.
    #[test]
    fn an_inactive_input_is_reported_without_being_a_fault() {
        let health = HealthEvent {
            input_inactive: 7,
            ..HealthEvent::default()
        };

        assert_eq!(health.total(), 0);
        assert!(health.is_clean());

        // It still travels, merges and subtracts like every other counter; it is
        // only the fault reading that leaves it out.
        let mut merged = health;
        merged.merge(&health);
        assert_eq!(merged.input_inactive, 14);
        assert_eq!(merged.since(&health).input_inactive, 7);

        // And the counter beside it, for the same source once it has delivered
        // at least one block, is a fault as it always was.
        let stalled = HealthEvent {
            input_xruns: 1,
            ..health
        };

        assert_eq!(stalled.total(), 1);
    }

    /// **An identifier is written as what it is called.**
    ///
    /// A `*_config` table holds JSON, and a row that has to be read against a
    /// running mixer is one whose identifiers are spelled the way every other
    /// place spells them: the URL-safe base64 a log line, a filename and a
    /// surface's own token all use. Transparent over the `u64`, it was a bare
    /// number nothing else in livemix names an identifier by.
    ///
    /// The binary side is untouched and has to be: it is what the websocket
    /// carries, and a number is both smaller and exactly what an identifier is.
    #[test]
    fn an_identifier_is_stored_as_the_text_it_prints_as() {
        let id = PortId::new(0x0102_0304_0506_0708);

        let json = musli::json::to_string(&id).expect("an identifier encodes");
        assert_eq!(json, format!("\"{id}\""));

        let back: PortId = musli::json::from_str(&json).expect("and decodes");
        assert_eq!(back, id);

        // Text that is not an identifier is refused rather than read as some
        // other one; see the `FromStr` this goes through.
        assert!(musli::json::from_str::<PortId>("\"nope\"").is_err());

        // And the binary side still carries the number.
        let bytes = musli::descriptive::to_vec(&id).expect("an identifier encodes");
        let back: PortId = musli::descriptive::from_slice(&bytes).expect("and decodes");
        assert_eq!(back, id);
        assert_eq!(
            musli::descriptive::from_slice::<u64>(&bytes).expect("as a number"),
            id.get()
        );
    }

    /// **Every rule survives the wire, including the two empty ones.**
    ///
    /// `Rule::All`/`Any` skip an empty `rules`, which is a fact about the shape
    /// of the *stored JSON*: an `all` with no rules is the identity rather than
    /// a special case, and `{"type":"all"}` is what livemix has always written.
    /// Said without naming a mode it took the field out of the binary encoding
    /// as well — and a variant of a tagged enum whose every field is skipped is
    /// one the descriptive decoder reads off the end of.
    ///
    /// What that cost was every request carrying one: `AddGraphLink` sends
    /// `Rule::never()` and nothing else, so **adding a rule was refused by the
    /// server without a word**. A refused body is answered by returning, which
    /// is silence on the wire and a button that does nothing on the surface.
    #[test]
    fn a_rule_survives_the_wire() {
        for rule in [
            Rule::never(),
            Rule::always(),
            Rule::not(Rule::always()),
            Rule::equals("node.name", "x"),
            Rule::all([Rule::equals("a", "1"), Rule::set("b")]),
        ] {
            let request = AddGraphLinkRequest {
                port: PortId::new(1),
                channel: 0,
                rule: rule.clone(),
            };

            let bytes = musli::descriptive::to_vec(&request).expect("a rule encodes");

            let back = musli::descriptive::from_slice::<AddGraphLinkRequest>(&bytes)
                .unwrap_or_else(|e| panic!("{rule} does not survive the wire: {e}"));

            assert_eq!(back.rule, rule);

            // And the same rule the other way, which is how a stored one
            // reaches a browser: the opening burst states every link there is,
            // so one that cannot be read costs the whole of it.
            let event = StateEvent::GraphLinkUpdated(GraphLinkUpdatedEvent {
                id: GraphLinkId::new(1),
                port: PortId::new(1),
                channel: 0,
                direction: Direction::Input,
                rule: rule.clone(),
                enabled: true,
            });

            let bytes = musli::descriptive::to_vec(&event).expect("an event encodes");

            musli::descriptive::from_slice::<StateEvent>(&bytes)
                .unwrap_or_else(|e| panic!("an event carrying {rule} does not survive: {e}"));
        }
    }

    /// And the shape the column holds is the shape it always held, which is the
    /// whole reason the attribute is there: an empty list is left out.
    #[test]
    fn an_empty_rule_is_stored_the_short_way() {
        assert_eq!(
            Rule::always().to_json().as_deref(),
            Ok("{\"type\":\"all\"}")
        );
        assert_eq!(Rule::never().to_json().as_deref(), Ok("{\"type\":\"any\"}"));
    }

    /// **A stored value is read by decoding it**, which is what lets a type say
    /// once — in its own `Text` decoder — how it is written down, instead of
    /// each reader spelling the same conversion out by hand.
    ///
    /// A channel and a colour are the two that used to have a helper apiece,
    /// and both are stored as the text they print as. What decodes is what a
    /// database actually holds, so the JSON is what is decoded from here rather
    /// than a value built in memory.
    #[test]
    fn a_stored_value_is_read_by_decoding_it() {
        let channel = value_from_json("\"FL\"").expect("a stored channel");
        assert_eq!(channel.decode::<Channel>(), Some(Channel::FrontLeft));

        let color = value_from_json("\"#336699ff\"").expect("a stored colour");
        assert_eq!(
            color.decode::<Color>(),
            Some(Color::new(0x33, 0x66, 0x99, 0xff))
        );

        // The scalars are the same door with the type filled in, and the
        // reading is what survives rather than the storage class: JSON cannot
        // tell `120` from `120.0`.
        let whole = value_from_json("120").expect("a stored number");
        assert_eq!(whole.decode::<i64>(), Some(120));
        assert_eq!(whole.as_f64(), Some(120.0));

        // And a value of the wrong shape reads as an absent row rather than as
        // a default somebody chose.
        assert_eq!(whole.decode::<Channel>(), None);
    }

    /// **What an identifier prints as is what it parses from.**
    ///
    /// The two halves are written separately — `Display` encodes base64, and
    /// `FromStr` decodes it — so nothing but this says they agree. They did not:
    /// `decode_slice` refuses an output buffer smaller than its *estimate* of
    /// the decoded length, and eight bytes of identifier print as eleven
    /// characters, which it estimates at nine. Every parse failed, and the one
    /// caller that parses an identifier out of text is the export route, so
    /// exporting a track answered "no tracks named" whatever was asked for.
    #[test]
    fn an_identifier_parses_back_from_what_it_prints() {
        for raw in [0u64, 1, 0x2a, u64::MAX, 0x0102_0304_0506_0708] {
            let id = PortId::new(raw);
            let text = id.to_string();

            assert_eq!(
                text.parse::<PortId>().ok(),
                Some(id),
                "{id} printed as {text:?} and did not parse back"
            );
        }

        // Not merely a decode, but the decode nothing else is: a string of the
        // right length that is not this identifier must not answer as if it
        // were.
        let a = PortId::new(1).to_string();
        let b = PortId::new(2).to_string();
        assert_ne!(a, b);
        assert_ne!(a.parse::<PortId>().ok(), b.parse::<PortId>().ok());
    }

    /// **Anything that is not a whole identifier is refused, not rounded off.**
    ///
    /// `decode_slice` fills what it can and leaves the rest of the buffer alone,
    /// so a short string used to decode into a valid identifier that was simply
    /// not the one written down — and the empty string decoded to zero. An
    /// identifier exists to be looked up, so one that names the wrong thing is
    /// worse than one that names nothing: `?track=` answered as though a track
    /// had been asked for.
    #[test]
    fn a_partial_identifier_is_not_an_identifier() {
        let whole = PortId::new(0x0102_0304_0506_0708).to_string();

        for text in ["", "A", "AQ", "AQI", &whole[..whole.len() - 1]] {
            assert!(
                text.parse::<PortId>().is_err(),
                "{text:?} parsed as an identifier"
            );
        }

        assert!(whole.parse::<PortId>().is_ok());
    }

    #[test]
    fn a_raw_identifier_round_trips_through_its_text() {
        for id in [RawId::EMPTY, RawId::new(1), RawId::new(u64::MAX)] {
            assert_eq!(id.to_string().parse(), Ok(id));
        }

        assert_eq!(RawId::new(0x2a).to_string(), "0x2a");
        assert_eq!(RawId::EMPTY.to_string(), "0x0");
        assert!(RawId::EMPTY.is_empty());
    }

    /// Every identifier is the same number underneath, and a raw one carries no
    /// kind, so the conversion both ways is the number and nothing else. What a
    /// key naming one *means* is decided by what the key is a path into.
    #[test]
    fn a_raw_id_converts_to_any_identifier() {
        let port = PortId::new(0x1122334455667788);
        let raw = RawId::from(port);

        assert_eq!(raw.to_string(), "0x1122334455667788");
        assert_eq!(raw.get(), port.get());
        assert!(!raw.is_empty());

        assert_eq!(PortId::from(raw), port);
        assert_eq!(BusId::from(raw).get(), port.get());
        assert_eq!(WindowId::from(raw).get(), port.get());

        for id in [
            RawId::from(BusId::new(7)),
            RawId::from(GraphLinkId::new(7)),
            RawId::from(PluginId::new(7)),
            RawId::from(SessionId::new(7)),
            RawId::from(DcaId::new(7)),
            RawId::from(WindowId::new(7)),
        ] {
            assert_eq!(id, RawId::new(7));
        }
    }

    #[test]
    fn reports_identifiers_it_cannot_read() {
        assert_eq!("2a".parse::<RawId>(), Err(ParseRawIdError::MissingPrefix));
        assert_eq!("".parse::<RawId>(), Err(ParseRawIdError::MissingPrefix));
        // `0x` decodes nothing at all, so it is turned away rather than read as
        // the empty identifier.
        assert_eq!("0x".parse::<RawId>(), Err(ParseRawIdError::InvalidId));
        assert_eq!("0xzz".parse::<RawId>(), Err(ParseRawIdError::InvalidId));
        // One identifier, one spelling: two keys naming the same window have to
        // compare equal as text as well as as keys.
        assert_eq!("0x2A".parse::<RawId>(), Err(ParseRawIdError::InvalidId));
        assert_eq!(
            "0x11223344556677889".parse::<RawId>(),
            Err(ParseRawIdError::InvalidId)
        );
    }

    #[test]
    fn insertion_points_round_trip_through_their_short_form() {
        for insertion in Insertion::ALL {
            assert_eq!(Insertion::from_str(insertion.short()), Ok(insertion));
        }

        assert_eq!(
            Insertion::from_str(Insertion::Unknown.short()),
            Ok(Insertion::Unknown)
        );
        assert_eq!(Insertion::from_str("elsewhere"), Err(()));
    }

    #[test]
    fn insertion_points_are_told_apart_by_their_two_halves() {
        // Every offered point is a distinct combination, which is what lets a
        // host offer them one at a time and have exactly one answer.
        let halves = Insertion::ALL.map(|i| (i.is_post_fader(), i.has_effects()));

        for (index, half) in halves.iter().enumerate() {
            assert!(
                !halves[..index].contains(half),
                "{:?} is not distinguishable from an earlier point",
                Insertion::ALL[index]
            );
        }
    }

    #[test]
    fn the_unknown_sentinel_behaves_as_the_plain_post_fader_point() {
        assert_eq!(
            Insertion::Unknown.is_post_fader(),
            Insertion::PostFader.is_post_fader()
        );
        assert_eq!(
            Insertion::Unknown.has_effects(),
            Insertion::PostFader.has_effects()
        );
    }

    #[test]
    fn narrowing_to_a_chain_keeps_the_side_of_the_fader() {
        for insertion in Insertion::ALL {
            let chain = insertion.to_chain();
            assert_eq!(chain.is_post_fader(), insertion.is_post_fader());
            assert!(Insertion::CHAINS.contains(&chain));
        }

        assert_eq!(Insertion::Unknown.to_chain(), Insertion::PostFader);
    }

    /// A chain member, as the placement rules see one. `char` stands for the
    /// plugin so a chain reads as what it is: a run of names either side of the
    /// fader, in order.
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Slot {
        name: char,
        insertion: Insertion,
        order: u32,
    }

    impl super::ChainPlugin for Slot {
        fn plugin_id(&self) -> super::PluginId {
            // Its name, so a chain can be written as characters and still be
            // addressed by identifier the way a real one is.
            super::PluginId::new(self.name as u64)
        }

        fn insertion(&self) -> Insertion {
            self.insertion
        }

        fn set_insertion(&mut self, insertion: Insertion) {
            self.insertion = insertion;
        }

        fn set_order(&mut self, order: u32) {
            self.order = order;
        }
    }

    fn chain(spec: &[(char, Insertion)]) -> Vec<Slot> {
        spec.iter()
            .enumerate()
            .map(|(order, &(name, insertion))| Slot {
                name,
                insertion,
                order: order as u32,
            })
            .collect()
    }

    /// The gap a client opens and the slot the server fills have to be the same
    /// slot, since the client is never told the chain was renumbered around the
    /// plugin it asked for; its own copy is the only record.
    #[test]
    fn both_ends_agree_where_an_added_plugin_lands() {
        const PRE: Insertion = Insertion::PreFader;
        const POST: Insertion = Insertion::PostFader;

        const EMPTY: &[(char, Insertion)] = &[];
        const ONE_PRE: &[(char, Insertion)] = &[('a', PRE)];
        const BOTH: &[(char, Insertion)] = &[('a', PRE), ('b', POST)];
        const TWO_PRE: &[(char, Insertion)] = &[('a', PRE), ('b', PRE), ('c', POST)];

        for (spec, insertion, position) in [
            (EMPTY, PRE, 0),
            (EMPTY, POST, 0),
            (ONE_PRE, PRE, 0),
            (ONE_PRE, PRE, 1),
            (ONE_PRE, POST, 0),
            (BOTH, PRE, 0),
            (BOTH, PRE, 1),
            (BOTH, POST, 0),
            (BOTH, POST, 1),
            (TWO_PRE, PRE, 1),
            // Past the end of the side being aimed at, which is what an add
            // with no particular gap in mind sends.
            (BOTH, PRE, 9),
            (BOTH, POST, 9),
        ] {
            // What the server does: insert at the gap, then renumber the run.
            let mut server = chain(spec);
            let destination = super::chain_destination(
                &server,
                insertion,
                usize::try_from(position).unwrap_or(usize::MAX),
            );
            server.insert(
                destination,
                Slot {
                    name: '+',
                    insertion,
                    order: destination as u32,
                },
            );
            super::renumber_chain(&mut server);

            // What the client does: renumber around a gap it leaves empty.
            let mut client = chain(spec);
            let gap = super::open_chain_gap(&mut client, insertion, position);

            assert_eq!(
                gap, server[destination].order,
                "the gap opened is not the slot filled, in {spec:?} at {insertion:?}/{position}"
            );

            for slot in &client {
                let same = server
                    .iter()
                    .find(|s| s.name == slot.name)
                    .expect("every member survives an insert");

                assert_eq!(
                    slot, same,
                    "{:?} is numbered differently by each end, in {spec:?}",
                    slot.name
                );
            }
        }
    }

    /// Taking a plugin out of one chain and putting it in another leaves both
    /// numbered from zero with no gap, which is what `ord` means. The client
    /// applies a cross-strip move to its own copy as it sends it, so a chain
    /// the two ends number differently is an effect that jumps when the next
    /// restate arrives.
    #[test]
    fn carrying_a_plugin_between_chains_renumbers_both() {
        const PRE: Insertion = Insertion::PreFader;
        const POST: Insertion = Insertion::PostFader;

        let mut source = chain(&[('a', PRE), ('b', PRE), ('c', POST)]);
        let mut destination = chain(&[('x', PRE), ('y', POST)]);

        assert!(
            super::detach_plugin(&mut source, super::PluginId::EMPTY).is_none(),
            "a plugin that is not in the chain cannot be taken out of it"
        );

        let plugin = super::detach_plugin(&mut source, super::PluginId::new('b' as u64))
            .expect("the plugin is in the chain it is being taken out of");

        let order = super::attach_plugin(&mut destination, plugin, POST, 0);

        assert_eq!(
            source.iter().map(|s| (s.name, s.order)).collect::<Vec<_>>(),
            [('a', 0), ('c', 1)],
            "the chain it left is not numbered from zero"
        );

        // Dropped at the head of the post-fader side, which is after the whole
        // of the pre-fader side in the run the two share.
        assert_eq!(
            destination
                .iter()
                .map(|s| (s.name, s.insertion, s.order))
                .collect::<Vec<_>>(),
            [('x', PRE, 0), ('b', POST, 1), ('y', POST, 2)],
            "the chain it joined did not take it at the gap it was dropped in"
        );

        assert_eq!(order, 1, "the number reported is not the number it has");
    }

    #[test]
    fn only_the_head_of_the_strip_has_to_be_kept_a_copy_of() {
        assert!(Insertion::PreFader.taps_dry());

        for insertion in Insertion::ALL.iter().skip(1) {
            assert!(!insertion.taps_dry(), "{insertion:?} reads a later point");
        }
    }

    /// The source channels the map lands on each destination channel, so a map
    /// can be checked as the routing it describes.
    fn routing(map: ChannelMap, from: usize, to: usize) -> Vec<Vec<usize>> {
        (0..to)
            .map(|t| (0..from).filter(|&f| map.get(f, t)).collect())
            .collect()
    }

    fn folding(from: usize, to: usize) -> Vec<Vec<usize>> {
        routing(ChannelMap::fold(from, to), from, to)
    }

    #[test]
    fn spectrum_bands_cover_dc_through_nyquist_without_gaps() {
        let bands = (0..DEFAULT_SPECTRUM_BANDS)
            .map(|index| spectrum_band(index, DEFAULT_SPECTRUM_BANDS, 48_000))
            .collect::<Vec<_>>();

        assert_eq!(bands[0].lower_hz, 0.0);
        assert_eq!(bands[0].upper_hz, 20.0);
        assert!((bands.last().unwrap().upper_hz - 24_000.0).abs() < 0.01);
        assert!(
            bands
                .windows(2)
                .all(|pair| (pair[0].upper_hz - pair[1].lower_hz).abs() < 0.01)
        );
    }

    #[test]
    fn fold_maps_channel_for_channel_at_equal_widths() {
        assert_eq!(folding(1, 1), vec![vec![0]]);
        assert_eq!(folding(2, 2), vec![vec![0], vec![1]]);
    }

    #[test]
    fn fold_duplicates_a_mono_source_across_every_channel() {
        assert_eq!(folding(1, 2), vec![vec![0], vec![0]]);
    }

    #[test]
    fn fold_sums_a_wider_source_into_a_mono_destination() {
        assert_eq!(folding(2, 1), vec![vec![0, 1]]);
    }

    #[test]
    fn fold_never_names_a_channel_the_source_does_not_have() {
        for from in 1..=MAX_CHANNELS {
            for to in 1..=MAX_CHANNELS {
                for sources in folding(from, to) {
                    assert!(
                        sources.iter().all(|&f| f < from),
                        "fold({from}, {to}) picked {sources:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn auto_is_distinct_from_an_explicitly_empty_map() {
        let auto = ChannelMap::AUTO;
        assert!(auto.is_auto());
        // An unset map is not silence: it resolves to the natural fold.
        assert_eq!(routing(auto.resolve(2, 2), 2, 2), vec![vec![0], vec![1]]);

        // Ticking a cell and then unticking it leaves an explicit map that
        // routes nothing, rather than falling back to the fold.
        let empty = auto.with(0, 0, true).with(0, 0, false);
        assert!(!empty.is_auto());
        assert!(empty.is_empty(2, 2));
        let empty_routing: Vec<Vec<usize>> = vec![vec![], vec![]];
        assert_eq!(routing(empty.resolve(2, 2), 2, 2), empty_routing);
    }

    #[test]
    fn assignments_round_trip_and_are_independent() {
        let map = ChannelMap::AUTO.with(0, 1, true).with(1, 0, true);

        // A swapped stereo pair: left feeds right and right feeds left.
        assert_eq!(routing(map, 2, 2), vec![vec![1], vec![0]]);

        // Clearing one assignment leaves the other alone.
        let map = map.with(1, 0, false);
        assert_eq!(routing(map, 2, 2), vec![Vec::new(), vec![0]]);
    }

    #[test]
    fn bits_round_trip_through_the_raw_representation() {
        let map = ChannelMap::AUTO.with(1, 1, true);
        assert_eq!(ChannelMap::from_bits(map.to_bits()), map);
        assert!(ChannelMap::from_bits(0).is_auto());
    }

    /// **A colour nobody chose is left unsaid, not written out.**
    ///
    /// `Color::EMPTY` is `(0, 0, 0, 0)`, which renders as `#00000000` —
    /// transparent black. So a caller that states both halves unconditionally
    /// paints an unstyled band in an invisible colour and writes its name in
    /// one: the text is there, laid out and selectable, and cannot be seen.
    /// That is what the tracks window did by formatting the two properties by
    /// hand instead of coming through here.
    ///
    /// Saying nothing is what lets the stylesheet's `var()` fallback decide,
    /// which is the whole point of this type.
    #[test]
    fn an_unchosen_colour_is_not_written_out() {
        use super::{Color, Style};

        assert_eq!(Style::EMPTY.port_style().to_string(), "");

        let half = Style::new(Color::new(0x11, 0x22, 0x33, 0xff), Color::EMPTY);

        assert_eq!(
            half.port_style().to_string(),
            "--port-color: #112233;",
            "the half that was chosen, and only it"
        );

        let both = Style::new(
            Color::new(0x11, 0x22, 0x33, 0xff),
            Color::new(0x44, 0x55, 0x66, 0xff),
        );

        assert_eq!(
            both.port_style().to_string(),
            "--port-color: #112233; --port-text-color: #445566;"
        );
    }

    /// **The lane a take is moved to survives the wire.**
    ///
    /// Both of these grew a field after they shipped, and the encoding is
    /// positional — so this is the assertion that a request built by a browser
    /// arrives at the server still saying which lane it meant. Without it the
    /// server reads a move as "slide it along the lane it is already in", which
    /// is a take that appears to move and is back where it started after a
    /// restart.
    #[test]
    fn a_snippet_request_carries_its_lane() {
        use super::{CopySnippetRequest, MoveSnippetRequest, SnippetId, TrackId};

        let track_id = TrackId::new(7);
        let snippet_id = SnippetId::new(9);

        let request = MoveSnippetRequest {
            snippet_id,
            at: 1_000,
            track_id: Some(track_id),
        };

        let bytes = musli::storage::to_vec(&request).expect("encodes");
        let back: MoveSnippetRequest = musli::storage::from_slice(&bytes).expect("decodes");

        assert_eq!(back.snippet_id, snippet_id);
        assert_eq!(back.at, 1_000);
        assert_eq!(back.track_id, Some(track_id));

        let request = CopySnippetRequest {
            snippet_id,
            at: 2_000,
            track_id: None,
        };

        let bytes = musli::storage::to_vec(&request).expect("encodes");
        let back: CopySnippetRequest = musli::storage::from_slice(&bytes).expect("decodes");

        assert_eq!(back.at, 2_000);
        assert_eq!(back.track_id, None);
    }

    /// **Both ends of the wire have to agree what a request will be answered
    /// at**, because the window a lane asks for is counted in buckets of the
    /// level it is about to be given. That is why the rule lives here rather
    /// than in the server that writes the summary: a window asked for in one
    /// unit and answered in another is a waveform drawn somewhere else on the
    /// take.
    #[test]
    fn a_request_lands_on_the_coarsest_level_it_can_use() {
        assert_eq!(peak_bucket(1), PEAK_BUCKET, "finer than the finest is it");
        assert_eq!(peak_bucket(PEAK_BUCKET), PEAK_BUCKET);
        assert_eq!(
            peak_bucket(PEAK_BUCKET * 2 - 1),
            PEAK_BUCKET,
            "not quite two buckets is one"
        );
        assert_eq!(peak_bucket(PEAK_BUCKET * 2), PEAK_BUCKET * 2);

        // Bounded by what is kept rather than running off the top, and every
        // answer is a level: a bucket that is not `PEAK_BUCKET << n` is one no
        // stored summary has.
        assert_eq!(peak_level(u32::MAX), PEAK_LEVELS - 1);

        for want in [1u32, 63, 64, 65, 1_000, 100_000, u32::MAX] {
            let bucket = peak_bucket(want);

            assert_eq!(bucket, PEAK_BUCKET << peak_level(want));
            assert!(bucket <= want.max(PEAK_BUCKET), "{want} got {bucket}");
        }
    }

    /// **A port written before ports had a signal is an audio port**, and so is
    /// one written by a build that knows a signal this one does not.
    ///
    /// The whole reason `Audio` is the zero rather than an `Unknown` sentinel
    /// beside it: `ALTER TABLE ... DEFAULT 0` has to mean what every existing
    /// row already is, or the migration is a backfill and every desk in
    /// existence comes back with its channels carrying nothing.
    #[test]
    fn an_unwritten_or_unreadable_signal_is_audio() {
        assert_eq!(Signal::from_stored(0), Signal::Audio);
        assert_eq!(Signal::default(), Signal::Audio);
        assert_eq!(Signal::default().to_stored(), 0);

        for unknown in [2, 3, 99, -1, i64::MIN, i64::MAX] {
            assert_eq!(
                Signal::from_stored(unknown),
                Signal::Audio,
                "a discriminant this build has no signal for carries audio"
            );
        }
    }

    /// Both spellings of a signal say the same thing, and both survive the round
    /// trip: the integer is what a `ports` row holds, the word is what the text
    /// encoding puts on the wire, and a build that disagreed with itself about
    /// which is which would store a port as one thing and send it as another.
    #[test]
    fn a_signal_round_trips_through_both_of_its_spellings() {
        for signal in [Signal::Audio, Signal::Midi] {
            assert_eq!(Signal::from_stored(signal.to_stored()), signal);
            assert_eq!(Signal::from_str(signal.short()), Ok(signal));
            assert_eq!(signal.to_string(), signal.short());
        }

        assert!(Signal::from_str("control").is_err());
        assert!(Signal::Midi.is_midi());
        assert!(!Signal::Audio.is_midi());
    }
}
