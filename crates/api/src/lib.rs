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

pub mod midi_device;
pub use self::midi_device::{MidiDevice, MidiRole};

pub mod midi_binding;
pub use self::midi_binding::{Grip, MidiMode, Takeover};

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
    /// One MIDI device this desk has been told about: a rule naming it, and
    /// what livemix does with what it sends.
    ///
    /// Opaque and drawn at random for the reason a [`SurfaceId`] is, and for one
    /// of its own: a device is *named by a rule* rather than by anything the
    /// graph hands out, precisely so that unplugging it and plugging it back in
    /// is the same device. An identifier derived from what the graph currently
    /// calls it would undo that on the first replug.
    pub struct MidiDeviceId;
    /// One mapping: a message from a device, and the control it moves.
    ///
    /// Opaque and drawn at random for the reason a [`MidiDeviceId`] is.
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

/// The meter levels of a target, one per channel.
///
/// A mono target only ever reports `left`; a stereo target reports both, in the
/// order the channels are laid out on the port or bus. Kept as a fixed pair
/// rather than a vector so the per-frame meter broadcast stays a flat,
/// allocation free copy, and so a level can live in a single atomic cell.
#[derive(Debug, Default, Encode, Decode, Clone, Copy, PartialEq)]
#[musli(Binary, packed)]
pub struct MeterLevels {
    /// The level of the first (left, or mono) channel.
    pub left: f32,
    /// The level of the second (right) channel; zero for a mono target.
    pub right: f32,
}

impl MeterLevels {
    /// Levels for a single-channel target.
    #[inline]
    pub const fn mono(level: f32) -> Self {
        Self {
            left: level,
            right: 0.0,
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
    /// The channel layout of the port.
    pub kind: Kind,
    /// What the port carries. Fixed when the port was made, and reported here
    /// because everything drawing a strip has to know which of the two it is
    /// looking at before it draws a single control.
    #[musli(default)]
    pub signal: Signal,
    /// The gain to set.
    pub gain: f32,
    /// The input trim, as a linear gain. Only an input port applies it; an
    /// output port always reports unity.
    pub trim: f32,
    /// Which of the port's channels are inverted. Beside the trim because it
    /// sits where the trim does, at the head of the strip; an output port has
    /// nothing ahead of it and always reports [`Polarity::FLAT`].
    pub polarity: Polarity,
    /// The balance across the port's channels. Only a stereo port has sides to
    /// balance; a mono port always reports centre.
    pub balance: f32,
    /// Whether the port is muted.
    pub mute: bool,
    /// Whether the port is soloed.
    pub solo: bool,
    /// Whether the port is exempt from an in-place solo, and present in the cue
    /// whenever anything is soloed. See [`SetSoloSafeRequest`].
    pub solo_safe: bool,
    /// Whether frequency-domain (spectrum) analysis is enabled for the port.
    pub analyze: bool,
    /// Where the port's meter (and analyzer) taps its signal.
    pub meter: Insertion,
    /// Whether this port is a monitor: somewhere the solo cue is heard. Only an
    /// output port can be one, so an input port always reports `false`.
    pub monitor: bool,
    /// Whether any lane tapping this strip is armed.
    ///
    /// **Derived, and reported rather than stored.** The button is a proxy for
    /// the lanes; what decides whether a take is captured is the lane's own arm
    /// and nothing else. See [`SetStripRecordRequest`].
    pub record: bool,
}

/// One source feeding a bus has changed.
#[derive(Debug, Encode, Decode)]
pub struct BusInputUpdatedEvent {
    /// The bus the source feeds.
    pub bus_id: BusId,
    /// The input port the signal is taken from.
    pub from_port: PortId,
    /// Whether the link is enabled in the browser.
    pub enabled: bool,
    /// The gain to set.
    pub gain: f32,
    /// How the source sits between the bus channels it is delivered into, from
    /// -1 (fully left) through 0 (centred) to +1 (fully right).
    pub balance: f32,
    /// Whether the port is muted.
    pub mute: bool,
    /// Whether the port is soloed.
    pub solo: bool,
    /// Whether the send is exempt from an in-place solo, and present in the cue
    /// whenever anything is soloed. See [`SetSoloSafeRequest`].
    pub solo_safe: bool,
    /// Whether frequency-domain (spectrum) analysis is enabled for this link.
    pub analyze: bool,
    /// Where the link's meter (and analyzer) taps its signal.
    pub meter: Insertion,
    /// Where this route injects the source signal, relative to the source
    /// fader.
    pub insertion: Insertion,
    /// Which source channels feed which channels of the bus.
    pub channels: ChannelMap,
}

/// One destination the bus mix is delivered to has changed.
///
/// The output side carries no fader: what leaves the bus has already passed the
/// bus fader and its chains, so a destination is nothing but a channel
/// assignment. Whether it delivers anything is that assignment resolved against
/// the two layouts in play, so it is not carried separately and cannot go stale
/// when one of them changes.
#[derive(Debug, Encode, Decode)]
pub struct BusOutputUpdatedEvent {
    /// The bus the mix comes from.
    pub bus_id: BusId,
    /// The output port the mix is delivered to.
    pub to_port: PortId,
    /// Which bus channels feed which channels of the destination.
    pub channels: ChannelMap,
}

/// One **direct out** — an input delivered straight to an output, with no bus in
/// between — has changed.
///
/// Shaped almost exactly like [`BusOutputUpdatedEvent`], and that is the whole
/// idea: a direct out carries no fader, so what is said about one is where it
/// reads and which channels it takes.
///
/// The one field the bus's own destination has not got is the **tap**, and the
/// difference is the model rather than an oversight: a bus's destination takes
/// the finished mix, while a direct out is taken off a *strip* and every strip
/// here has four points. See [`DIRECT_OUT_INSERTION`], which is what one reads
/// until somebody moves it.
#[derive(Debug, Encode, Decode)]
pub struct PortOutputUpdatedEvent {
    /// The input port the signal is taken from.
    pub from_port: PortId,
    /// The output port it is delivered to.
    pub to_port: PortId,
    /// Which source channels feed which channels of the destination.
    pub channels: ChannelMap,
    /// Where on the source strip the signal is taken.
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
    /// The channel layout of the bus: how wide its mix is, and the default
    /// routing the links on either side of it take.
    pub kind: Kind,
    /// What the bus carries. Fixed when it was made, and reported here for the
    /// reason a port's is: everything drawing a strip has to know which of the
    /// two before it draws a control.
    #[musli(default)]
    pub signal: Signal,
    /// The gain of the bus.
    pub gain: f32,
    /// How the finished mix sits between the bus's channels, from -1 (fully
    /// left) through 0 (centred) to +1 (fully right). Only a stereo bus has
    /// sides to balance; a mono bus always reports centre.
    pub balance: f32,
    /// Whether the bus is muted.
    pub mute: bool,
    /// Whether the bus is soloed.
    pub solo: bool,
    /// Whether the bus is exempt from an in-place solo, and present in the cue
    /// whenever anything is soloed. A reverb return is a bus, and is the case
    /// this exists for. See [`SetSoloSafeRequest`].
    pub solo_safe: bool,
    /// Where the bus's meter (and analyzer) taps its signal.
    pub meter: Insertion,
    /// Whether frequency-domain (spectrum) analysis is enabled for the bus.
    /// Each source feeding the bus carries its own.
    pub analyze: bool,
    /// Whether any lane tapping this strip is armed; see
    /// [`PortUpdatedEvent::record`].
    pub record: bool,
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

/// One published window of cycle timings, as accumulated rather than as
/// averaged.
///
/// The raw accumulators are what travel and what is stored, never a finished
/// average and deviation, because these five numbers **merge**: two adjacent
/// windows combine by taking the smaller `min`, the larger `max` and the sums of
/// the rest, and the average and the deviation of the pair then come out exact.
///
/// That is the whole reason the chart can zoom. Merging bars is not averaging
/// averages, which is a different number, and wrong in precisely the case the
/// chart is read for: one slow cycle in an otherwise quiet minute survives a
/// merge as the merged window's `max`, where an average of averages would bury
/// it.
/// **Not `Copy` since the devices joined it**, which is deliberate rather than
/// merely a consequence: a window is a small allocation now, and every path that
/// used to copy one has to say that it is cloning a list. The audio thread
/// already builds a `Vec<DeviceHealth>` on the same one-second tick that pushes
/// this, so nothing on that path acquired a new *kind* of work — see
/// `SharedState::update_timings`.
#[derive(Debug, Default, Clone, PartialEq, Eq, Encode, Decode)]
pub struct TimingSample {
    /// The sum of every cycle measured in the window.
    pub sum: u64,
    /// The sum of each of those cycles squared; see [`TimingSample::deviation`].
    pub sum_squares: u64,
    /// How many cycles were measured.
    pub count: u64,
    /// The fastest cycle in the window.
    pub min: u64,
    /// The slowest cycle in the window, which is what a window is judged by: the
    /// graph waits for nobody, so one late cycle is a glitch however quiet the
    /// rest of the second was.
    pub max: u64,
    /// What went wrong *during this window*, and not since the counters were
    /// last cleared.
    ///
    /// A delta rather than a running total, because that is the only form that
    /// merges: two adjacent windows combine by adding, exactly as the sums
    /// above do, so the column a merge produces is the glitches that happened
    /// under it. Totals would have to be subtracted rather than added, and the
    /// subtraction would be wrong across a clear.
    ///
    /// It is worked out on the server, where the counters are monotonic and the
    /// window before this one is still to hand. A client diffing what it is sent
    /// could only ever difference two readings that had already been differenced
    /// for it.
    pub health: HealthEvent,
    /// The same window seen per device, for a backend that opens its own.
    ///
    /// **In the window rather than in a ring of its own**, so that one sequence
    /// numbers both and a column of the chart cannot be showing the desk at one
    /// moment and a device at another. It also means the zoom is free: merging a
    /// column merges its devices by the same rule, and a device is matched by
    /// name so an endpoint that came or went inside a merged stretch still has
    /// exactly its own troubles under it.
    ///
    /// Empty for a graph backend, which has one clock for the whole of itself
    /// and nothing per device to say — so on PipeWire this costs a window
    /// nothing at all.
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub devices: Vec<DeviceWindow>,
}

impl TimingSample {
    /// Whether anything was measured. A window of zeroes is not a machine with
    /// nothing to do, it is a machine that has not reported.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Fold another window into this one, giving the window that spans both.
    ///
    /// Exact, not approximate, which is the property the whole chart rests on.
    pub fn merge(&mut self, other: &TimingSample) {
        // Ahead of the tests below, and outside both of the early returns: a
        // glitch counted in a window whose cycles were never timed is still a
        // glitch, and dropping it because the timings beside it were empty is
        // the one way a merged column could report fewer faults than the
        // windows under it. The devices are folded here for the same reason —
        // an endpoint's trouble outlives a second in which nothing was timed.
        self.health.merge(&other.health);
        self.merge_devices(&other.devices);

        if other.is_empty() {
            return;
        }

        // An empty window has a `min` of zero, which would win every comparison
        // and report a fastest cycle that was never measured.
        if self.is_empty() {
            let health = self.health;
            let devices = mem::take(&mut self.devices);

            self.clone_from(other);

            self.health = health;
            self.devices = devices;
            return;
        }

        self.sum = self.sum.saturating_add(other.sum);
        self.sum_squares = self.sum_squares.saturating_add(other.sum_squares);
        self.count = self.count.saturating_add(other.count);
        self.min = self.min.min(other.min);
        self.max = self.max.max(other.max);
    }

    /// Fold another window's devices into these, **matched by name**.
    ///
    /// A device livemix opened part-way through a merged stretch appears in only
    /// some of the windows under it, and one it closed in the rest — so a merge
    /// that walked the two lists in step would put one endpoint's troubles under
    /// another's name the moment the lists differed by a single entry.
    ///
    /// Linear against a list that is as long as the machine has endpoints, which
    /// is a handful; a map keyed by a `String` per column would allocate far more
    /// than the scan costs.
    fn merge_devices(&mut self, others: &[DeviceWindow]) {
        for other in others {
            match self
                .devices
                .iter_mut()
                .find(|device| device.device == other.device)
            {
                Some(device) => device.merge(other),
                None => self.devices.push(other.clone()),
            }
        }
    }

    /// The mean cycle across the window.
    #[inline]
    pub fn average(&self) -> u64 {
        if self.count == 0 {
            return 0;
        }

        self.sum / self.count
    }

    /// How far a typical cycle in the window sat from its average.
    ///
    /// The reading that says whether an average is worth trusting: a graph whose
    /// cycles all take much the same time and one that alternates between idle
    /// and nearly-late have the same average and are not the same machine to mix
    /// on, and it is the second that is about to glitch.
    ///
    /// Worked out in floating point rather than in integers, because
    /// `E[x^2] - E[x]^2` subtracts two nearly equal numbers whenever the spread
    /// is small (the common case), and in `u64` that borrows below zero and
    /// wraps. Clamped at zero for the same reason: with the terms this close,
    /// rounding alone can put a variance that is really zero a hair under it.
    #[inline]
    pub fn deviation(&self) -> u64 {
        if self.count == 0 {
            return 0;
        }

        let count = self.count as f64;
        let mean = self.sum as f64 / count;
        let variance = (self.sum_squares as f64 / count) - (mean * mean);
        variance.max(0.0).sqrt() as u64
    }
}

/// Every window the server is still keeping, oldest first.
///
/// Sent whole when a client connects and never again: [`TimingsWindowsEvent`]
/// carries the windows published after it, which each client appends to the copy
/// it was handed. Restating an hour of history once a second would be the same
/// hundred kilobytes over and over to say that one second had passed.
///
/// This is also exactly what is written to the `cache` table on the way out, so
/// the history survives a restart rather than starting from nothing every time
/// livemix is launched.
#[derive(Debug, Default, Encode, Decode)]
pub struct TimingsHistoryEvent {
    /// Which window `samples[0]` is, counted from the first the server ever
    /// published.
    ///
    /// A position in the history has to be nameable in a way that survives the
    /// ring rolling forward, or a chart zoomed into a stretch of the past would
    /// slide off it one window a second. An index from the front cannot do
    /// that; this can.
    ///
    /// Cached along with the windows and put back with them, so the numbering
    /// carries across a restart. A browser records which stretch of the chart it
    /// is looking at in these terms, and a run that started counting from zero
    /// again would leave it frozen on some unrelated minute.
    pub first: u64,
    /// Oldest first, so appending is a push and the newest is the last.
    pub samples: Vec<TimingSample>,
}

impl TimingsHistoryEvent {
    /// Encode for the `cache` table.
    ///
    /// `musli::storage` rather than the JSON every `config` row is written in:
    /// this is an hour of numbers that nobody edits by hand and only this build
    /// reads back, so the compact positional format is the right one, and the
    /// column it lands in is `ANY` precisely so a blob can be stored beside the
    /// text and integers the other keys use.
    ///
    /// The format is positional, so a field added to [`TimingSample`] will not
    /// read against bytes written by an older build. That is why
    /// [`Self::from_storage`] is allowed to fail and why the caller treats a
    /// failure as "no history yet" rather than as an error: a cache that cannot
    /// be read is a cache to throw away, not a startup to abort.
    pub fn to_storage(&self) -> Result<Vec<u8>, musli::storage::Error> {
        musli::storage::to_vec(self)
    }

    /// Decode what [`Self::to_storage`] wrote.
    pub fn from_storage(bytes: &[u8]) -> Result<Self, musli::storage::Error> {
        musli::storage::from_slice(bytes)
    }
}

/// The windows published since the last of these, to be appended to the history
/// the client was handed on connect.
///
/// The windows themselves rather than the live reading in [`TimingsEvent`],
/// because the two are not on the same clock: the audio thread publishes a
/// window when it has accumulated a second of cycles, and the socket ticks on a
/// second of its own. They drift, so a client appending whatever the live
/// reading happened to be at each tick stored some windows twice and missed
/// others: invisible while a window was only cycle times, and a lie the moment
/// one carries the glitches that happened under it.
///
/// So the server sends what it has actually stored, and says where it goes.
/// Usually one window, sometimes none, in which case nothing is sent at all.
#[derive(Debug, Default, Encode, Decode)]
pub struct TimingsWindowsEvent {
    /// Which window `samples[0]` is; see [`TimingsHistoryEvent::first`]. Always
    /// the one after the last window this client was sent, so a gap is a client
    /// that fell further behind than the server keeps.
    pub first: u64,
    /// Oldest first.
    pub samples: Vec<TimingSample>,
}

/// What one device livemix has open has had to put up with, and put the desk
/// through, since it was opened.
///
/// **A desk-wide count says a machine is glitching; this says which device and
/// which way round.** A backend that opens its own devices has as many clocks as
/// it has endpoints, each with a buffer of its own that can be set separately —
/// so "something xrun" is not a diagnosis, and the reading somebody actually
/// needs is which endpoint could not keep up and whether it was livemix that was
/// late to it or it that was late to livemix. [`HealthEvent`] is still what the
/// tray and the badge read; these are what the DSP panel breaks that down into.
///
/// **Totals since the stream was opened, not a rolling window.** Changing a
/// device's buffer size reopens it, which starts these at zero — and that is
/// exactly the question they are read for: a size is set, and what it does is
/// whatever climbs from there. A rolling minute would answer a different
/// question and would take the evidence away while somebody was reading it.
///
/// Empty for a graph backend, which has one clock for the whole of itself and
/// nothing per device to say.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct DeviceHealth {
    /// The name the device is published under, which is what ties this reading
    /// to the row that names it on the settings page and in the patchbay.
    pub device: String,
    /// What it is: played into, or read from. See [`Role`].
    pub role: Role,
    /// What livemix opened it at, in frames. The same number
    /// [`graph::period::RUNNING`] carries, repeated here so a reading and the
    /// size it is about arrive together.
    pub period: u32,
    /// How many frames the buffer audio actually moves through holds. See
    /// [`graph::period::BUFFER`].
    pub buffer: u32,
    /// Frames a render device was going to be missing by its next wake.
    ///
    /// **livemix did not produce enough.** The remedy is upstream of the device:
    /// a larger block size, or less work per cycle.
    pub short: u64,
    /// Wakes at which a render device had already run dry.
    ///
    /// **livemix did not arrive in time**, whatever it was carrying. The device
    /// played the end of its buffer and then played whatever was left in it
    /// before this thread was next scheduled, so the remedy is a larger buffer
    /// on *this device* — no amount of mixing headroom reaches it.
    pub late: u64,
    /// Packets a capture device reported as discontinuous.
    ///
    /// **The device dropped frames because livemix read them too late.** The
    /// engine keeps one buffer and overwrites it whether or not anybody read it;
    /// this is the only record that anything was lost, since what arrives is
    /// simply shorter.
    pub discontinuities: u64,
    /// Cycles a capture device could not supply a whole block for, and
    /// contributed silence to.
    ///
    /// **The one that names who held the desk up.** Every other counter here is
    /// a device being served badly; this is a device serving the desk badly.
    pub missed: u64,
    /// Frames its buffering threw away because it filled.
    pub dropped: u64,
    /// Frames its buffering invented because it ran dry.
    pub starved: u64,
    /// The least it has had in hand at a service since it was opened, in frames.
    ///
    /// **The only reading here that answers before anything has gone wrong.**
    /// Every counter above is a fault that has already been heard; this is how
    /// close the device came to one, which is what "is this buffer size viable
    /// on this machine" is really asking. A device that has run for ten minutes
    /// and never dropped below three hundred frames has room to spare; one that
    /// touched four is a scheduling hiccup away from the counters above moving,
    /// and having not glitched *yet* says nothing about the next minute.
    ///
    /// What "in hand" is differs by side, because what runs out differs by side.
    /// On a playback device it is what the endpoint still had to play when
    /// livemix arrived — everything it puts out between two wakes comes out of
    /// that. On a capture device it is what was waiting over and above the block
    /// the cycle took, since at zero the next cycle is the one it misses.
    ///
    /// `None` until it has been served once.
    pub slack: Option<u32>,
}

/// One device's troubles **over one published window**, which is what puts it
/// on the same chart as everything else.
///
/// [`DeviceHealth`] is a total since the endpoint was opened, and a total is the
/// one form that cannot be drawn against time: every column of a chart made from
/// one would be at least as tall as the column before it, so a device that
/// glitched once an hour ago would read as glitching still. This is the same
/// counters differenced window by window ([`DeviceWindow::since`]), which is the
/// only form that **merges** — and merging exactly is what lets the chart zoom
/// without losing the moment somebody zoomed in to find. Same argument, same
/// shape, as [`TimingSample::health`].
///
/// The sizes ride along because a count of frames means nothing without them: a
/// device that dropped forty frames out of a buffer of nine hundred and sixty
/// and one that dropped forty out of a hundred and twenty are not the same
/// report.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct DeviceWindow {
    /// The name it is published under; see [`DeviceHealth::device`]. What ties a
    /// column here to the device it is about, across a merge and across windows
    /// in which the endpoint was not open at all.
    pub device: String,
    /// What it is: played into, or read from. See [`Role`].
    pub role: Role,
    /// What it was open at over this window, in frames, and how much the buffer
    /// audio moves through holds. Carried rather than differenced: a size is a
    /// state and not a count, so a merge takes the **later** of two rather than
    /// adding them.
    pub period: u32,
    pub buffer: u32,
    /// The least it had in hand at any service in this window, in frames.
    ///
    /// A minimum rather than a sum, so a merge takes the smaller of two — the
    /// worst moment in a stretch is the worst moment in one of its halves.
    /// `None` is a window in which it was never served, which is not the same as
    /// one in which it had no room.
    pub slack: Option<u32>,
    /// The six counters, each a delta over this window. See [`DeviceHealth`] for
    /// what every one of them means; they are the same counters and this is the
    /// same reading, differenced.
    pub short: u64,
    pub late: u64,
    pub discontinuities: u64,
    pub missed: u64,
    pub dropped: u64,
    pub starved: u64,
}

impl DeviceWindow {
    /// Every counter added up, which is what a bar's height is drawn from.
    ///
    /// All six are faults here, unlike [`HealthEvent::total`], which has one
    /// counter to leave out: a device has nothing that reads non-zero in the
    /// ordinary course of starting up.
    #[inline]
    pub fn total(&self) -> u64 {
        let DeviceWindow {
            device: _,
            role: _,
            period: _,
            buffer: _,
            slack: _,
            short,
            late,
            discontinuities,
            missed,
            dropped,
            starved,
        } = *self;

        short
            .saturating_add(late)
            .saturating_add(discontinuities)
            .saturating_add(missed)
            .saturating_add(dropped)
            .saturating_add(starved)
    }

    /// This device's totals relative to where they stood at the end of the last
    /// window, which is what one window's worth of trouble *is*.
    ///
    /// The sizes and the slack are carried rather than differenced; see the
    /// fields.
    pub fn since(health: &DeviceHealth, baseline: Option<&DeviceHealth>) -> DeviceWindow {
        // A device opened during this window has no baseline, and its totals are
        // then already the window's own: it counted nothing before it existed.
        let zero = DeviceHealth {
            device: health.device.clone(),
            role: health.role,
            period: health.period,
            buffer: health.buffer,
            short: 0,
            late: 0,
            discontinuities: 0,
            missed: 0,
            dropped: 0,
            starved: 0,
            slack: None,
        };

        let baseline = baseline.unwrap_or(&zero);

        DeviceWindow {
            device: health.device.clone(),
            role: health.role,
            period: health.period,
            buffer: health.buffer,
            slack: health.slack,
            short: health.short.saturating_sub(baseline.short),
            late: health.late.saturating_sub(baseline.late),
            discontinuities: health
                .discontinuities
                .saturating_sub(baseline.discontinuities),
            missed: health.missed.saturating_sub(baseline.missed),
            dropped: health.dropped.saturating_sub(baseline.dropped),
            starved: health.starved.saturating_sub(baseline.starved),
        }
    }

    /// Fold another window of the **same device** into this one.
    ///
    /// Counts add, sizes take the later, and the slack takes the smaller. The
    /// caller matches by [`DeviceWindow::device`]; merging two devices would be
    /// a column that says one endpoint did what two of them did.
    #[inline]
    pub fn merge(&mut self, other: &DeviceWindow) {
        self.short = self.short.saturating_add(other.short);
        self.late = self.late.saturating_add(other.late);
        self.discontinuities = self.discontinuities.saturating_add(other.discontinuities);
        self.missed = self.missed.saturating_add(other.missed);
        self.dropped = self.dropped.saturating_add(other.dropped);
        self.starved = self.starved.saturating_add(other.starved);

        // Later wins, and `other` is always the later of the two: a merge walks
        // the history forwards. A size that changed under a merged column is a
        // device that was reopened inside it, and what it is running at *now* is
        // the honest answer to a reading labelled with its size.
        self.period = other.period;
        self.buffer = other.buffer;
        self.role = other.role;

        // The worst moment in a stretch is the worst moment in one of its
        // halves; a window in which it was never served has no worst moment and
        // must not win over one that has.
        self.slack = match (self.slack, other.slack) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }
}

/// What every device livemix has open is doing, published together because they
/// are read together: the question is which of them is the problem.
#[derive(Debug, Default, Clone, PartialEq, Eq, Encode, Decode)]
pub struct DevicesHealthEvent {
    /// One per open endpoint, in the order the backend holds them. Empty for a
    /// backend with no devices of its own.
    pub devices: Vec<DeviceHealth>,
}

/// An event emitted to provide diagnostics to the connected client about the
/// state of the DSP by how long it takes to process audio samples.
#[derive(Debug, Encode, Decode)]
pub struct TimingsEvent {
    /// The sum of samples.
    pub sum: u64,
    /// The sum of each sample squared.
    ///
    /// Published rather than a finished deviation, exactly as `sum` is published
    /// rather than an average: with `count` beside them these three are the whole
    /// of what any spread can be worked out from, and a reader wanting the
    /// variance has `sum_squares / count - (sum / count)^2` without the server
    /// having to guess which of the two forms it wanted.
    pub sum_squares: u64,
    /// The number of samples.
    pub count: u64,
    /// The minimum timing.
    pub min: u64,
    /// The maximum timing.
    pub max: u64,
    /// What has gone wrong over the last [`HEALTH_WINDOW`] published windows.
    ///
    /// A rolling minute rather than a total since livemix started, so that it
    /// falls back to zero once a machine stops glitching and there is nothing to
    /// dismiss. Every reader gets this same reading (the tray, the status bar,
    /// and the DSP window), which is the whole point of the server working it
    /// out. See [`HealthEvent`].
    pub health: HealthEvent,
}

/// How many published windows [`TimingsEvent::health`] covers.
///
/// The server publishes one a second, so this is the last minute.
///
/// Stated here rather than on either side of the socket, because it is what that
/// field *means*: anything labelling the number has to name the same stretch the
/// server summed it over, and a tray saying "glitches" while a browser says "in
/// the last minute" would be two readings of one counter that disagree about
/// what they are counting.
pub const HEALTH_WINDOW: usize = 60;

/// DSP health counters. Any non-zero value [`HealthEvent::total`] counts is an
/// audible glitch.
///
/// Every buffer in a process cycle is exactly one cycle (`node.duration`) long,
/// and the cycle cannot wait for anything: audio that is not there when the
/// cycle runs is silence, and a buffer that is not the expected length has been
/// truncated or padded. The counters name exactly those two failures, on each
/// side of the mix.
///
/// Three further counters cover failures that leave no gap behind and so are
/// invisible to the four above: a peer that never reads what it was handed
/// ([`Self::output_stalled`]), and a port on either side that silently takes no
/// part in the cycle at all ([`Self::input_inactive`],
/// [`Self::output_inactive`]). All three can run for minutes while every other
/// counter reads zero.
///
/// **Not-yet is not a fault, and the inactive pair is where it goes.** A port or
/// a mix still negotiating, or one that has never produced a block, is silent
/// without having dropped anything, and counting it as an xrun would mean every
/// link ever made reads as a glitch for as long as the window holds it. Only one
/// of the pair is left out of [`Self::total`], though — see there.
///
/// The same numbers say two different things depending on where they are read,
/// and the difference matters:
///
/// - As **running totals**, inside the backend, where the audio thread only ever
///   adds to them.
/// - As a **delta**, everywhere else. [`TimingSample::health`] is what went
///   wrong under one window, and [`TimingsEvent::health`] is the last
///   [`HEALTH_WINDOW`] of those added up. Only this form adds up at all, which is
///   what lets the chart merge columns.
///
/// Nothing outside the backend ever sees the running total, and nothing needs to
/// clear anything. A total only goes up, so it had to have a baseline moved
/// under it by hand to stay useful, and until somebody did that the tray went on
/// warning about a fault from an hour ago: a warning that has to be ignored to
/// be used. A rolling minute answers the question either of them is actually
/// read for, which is whether it is glitching *now*.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct HealthEvent {
    /// A connected input mix had no data ready when the cycle ran, so it
    /// contributed silence.
    ///
    /// Only counted once that source has delivered at least one block. Before
    /// that it is [`Self::input_inactive`] instead — see there for why.
    pub input_xruns: u64,
    /// An input mix took no part in the cycle and had none to take: its buffers
    /// were not negotiated yet, it had never delivered a block, or the block it
    /// handed over was empty.
    ///
    /// The way in of what [`Self::output_inactive`] is on the way out, and told
    /// apart from [`Self::input_xruns`] for the same reason. A mix is listed
    /// from the moment its IO area is mapped, which is before its buffers exist
    /// and before the peer has run a cycle, and an async IO area decouples the
    /// two ends by a further cycle — so every source that starts playing is
    /// silent for a few cycles by construction. Counted as xruns, that painted a
    /// fault across a rolling minute of the whole desk's health every time
    /// anything began to play.
    ///
    /// Sustained counts are the reading worth having: a source that never
    /// finishes negotiating, or one still linked that has stopped producing.
    pub input_inactive: u64,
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
    /// A MIDI message reached an output port and did not leave it.
    ///
    /// **Not the same thing as a message that had to wait.** A cycle carrying
    /// more than the negotiated buffer holds publishes what fits and the rest
    /// lead the next cycle, which costs a cycle of latency and loses nothing;
    /// that is the ordinary answer and is counted nowhere. This is the case with
    /// no such answer: a single message larger than an entire buffer, which
    /// cannot be split because a sequence item is a whole message, and a channel
    /// already holding as many as it is provisioned for.
    ///
    /// An xrun in the sense that matters — signal handed to livemix that did not
    /// come out the other side — and worth its own row rather than folding into
    /// [`Self::output_stalled`], because the two say opposite things about
    /// whose fault it is: a stall is a peer that cannot keep pace, and this is
    /// livemix declining to carry something.
    #[musli(default)]
    pub output_events_dropped: u64,
    /// A block of a recording was dropped because the buffer between the audio
    /// thread and the disk was full: the writer has not run in the couple of
    /// seconds that buffer holds, so there is a hole in the take.
    ///
    /// An xrun like any other here, and reported as one deliberately. It is the
    /// *only* thing a slow disk is allowed to do — the process callback never
    /// waits on one, so a recording that cannot keep up loses audio rather than
    /// costing a cycle.
    pub track_overruns: u64,
    /// A block of playback was not there when the cycle wanted it, so the track
    /// contributed silence.
    ///
    /// The same fault seen from the other end. Expected for a cycle or two after
    /// a seek, which is what a seek sounds like; sustained counts mean the disk
    /// is not keeping up with what is being played back.
    pub track_underruns: u64,
    /// The graph asked for a cycle livemix cannot run — a quantum past the
    /// limit its buffers are advertised against, or a cycle whose clock has not
    /// been reported yet — so the cycle was skipped whole.
    ///
    /// **Skipped rather than fatal, which is why it is counted.** Growing every
    /// accumulator from the realtime callback is not on offer, and neither is
    /// ending audio for the life of the process over a daemon configured with a
    /// larger `clock.quantum-limit` than livemix was built for: the condition
    /// clears itself the moment the graph comes back inside the limit, and a
    /// counter is what says it happened at all.
    pub cycles_skipped: u64,
    /// Frames thrown away because a capture device's clock ran ahead of the one
    /// livemix is pacing against, and the buffer between them filled.
    ///
    /// **The one fault that belongs to having more than one clock**, which is a
    /// state a graph server hides and a backend opening devices directly cannot.
    /// Two cards nominally at 48k are not at the same 48k, so livemix reads each
    /// capture endpoint at a ratio that holds its buffer near a target fill; that
    /// loop absorbs real drift, which is parts per million. Reaching the bound
    /// means something else — a device that stopped, a wake that never came.
    pub drift_dropped: u64,
    /// Frames invented, because it ran behind and the buffer ran dry.
    ///
    /// The same fault from the other side, and read together with
    /// [`Self::drift_dropped`]: one of them climbing says which way the clocks
    /// are apart, and both climbing says the wakes are not arriving at all.
    pub drift_starved: u64,
}

impl HealthEvent {
    /// Whether nothing went wrong. Zero across the board is the reading this is
    /// consulted for, so it is worth a name.
    #[inline]
    pub fn is_clean(&self) -> bool {
        self.total() == 0
    }

    /// Every counter that names a *fault*, added up — which is what anything
    /// reporting whether something went wrong wants rather than what.
    ///
    /// **[`Self::input_inactive`] is deliberately not in it.** It reads non-zero
    /// for a few cycles every time anything starts playing, because a link is
    /// silent by construction until both of its ends have run a cycle, and
    /// silence mixed for a source with nothing to give is the correct output
    /// rather than a gap in anything. Counted here it would colour the tray and
    /// the status badge for a rolling minute after every stream that begins — a
    /// warning that has to be ignored to be used, which is what this reading was
    /// made a rolling minute to stop being. It is still reported in the DSP
    /// panel, where a sustained count is the reading worth having.
    ///
    /// [`Self::output_inactive`] *is* counted, and the asymmetry is real: a
    /// silent output port leaves its peers re-reading the block they already
    /// have, which is audible. A silent input leaves silence, which is what the
    /// source was giving.
    #[inline]
    pub fn total(&self) -> u64 {
        let HealthEvent {
            input_xruns,
            input_inactive: _,
            output_xruns,
            input_size_mismatch,
            output_size_mismatch,
            output_stalled,
            output_inactive,
            output_events_dropped,
            track_overruns,
            track_underruns,
            cycles_skipped,
            drift_dropped,
            drift_starved,
        } = *self;

        input_xruns
            .saturating_add(output_xruns)
            .saturating_add(input_size_mismatch)
            .saturating_add(output_size_mismatch)
            .saturating_add(output_stalled)
            .saturating_add(output_inactive)
            .saturating_add(output_events_dropped)
            .saturating_add(track_overruns)
            .saturating_add(track_underruns)
            .saturating_add(cycles_skipped)
            .saturating_add(drift_dropped)
            .saturating_add(drift_starved)
    }

    /// These counters relative to an earlier `baseline`, per counter, saturating
    /// at zero.
    ///
    /// This is what "cleared" means where they are kept as running totals, and
    /// it is also how a window's own glitch count is arrived at: the totals at
    /// the end of it against the totals at the end of the one before. The totals
    /// themselves only ever go up.
    #[inline]
    pub fn since(&self, baseline: &HealthEvent) -> HealthEvent {
        HealthEvent {
            input_xruns: self.input_xruns.saturating_sub(baseline.input_xruns),
            input_inactive: self.input_inactive.saturating_sub(baseline.input_inactive),
            output_xruns: self.output_xruns.saturating_sub(baseline.output_xruns),
            input_size_mismatch: self
                .input_size_mismatch
                .saturating_sub(baseline.input_size_mismatch),
            output_size_mismatch: self
                .output_size_mismatch
                .saturating_sub(baseline.output_size_mismatch),
            output_stalled: self.output_stalled.saturating_sub(baseline.output_stalled),
            output_inactive: self
                .output_inactive
                .saturating_sub(baseline.output_inactive),
            output_events_dropped: self
                .output_events_dropped
                .saturating_sub(baseline.output_events_dropped),
            cycles_skipped: self.cycles_skipped.saturating_sub(baseline.cycles_skipped),
            track_overruns: self.track_overruns.saturating_sub(baseline.track_overruns),
            track_underruns: self
                .track_underruns
                .saturating_sub(baseline.track_underruns),
            drift_dropped: self.drift_dropped.saturating_sub(baseline.drift_dropped),
            drift_starved: self.drift_starved.saturating_sub(baseline.drift_starved),
        }
    }

    /// Add another window's counters to these.
    ///
    /// Only ever meaningful between two deltas: adding two running totals is
    /// not a total of anything. See [`TimingSample::health`].
    #[inline]
    pub fn merge(&mut self, other: &HealthEvent) {
        self.input_xruns = self.input_xruns.saturating_add(other.input_xruns);
        self.input_inactive = self.input_inactive.saturating_add(other.input_inactive);
        self.output_xruns = self.output_xruns.saturating_add(other.output_xruns);
        self.input_size_mismatch = self
            .input_size_mismatch
            .saturating_add(other.input_size_mismatch);
        self.output_size_mismatch = self
            .output_size_mismatch
            .saturating_add(other.output_size_mismatch);
        self.output_stalled = self.output_stalled.saturating_add(other.output_stalled);
        self.output_inactive = self.output_inactive.saturating_add(other.output_inactive);
        self.output_events_dropped = self
            .output_events_dropped
            .saturating_add(other.output_events_dropped);
        self.cycles_skipped = self.cycles_skipped.saturating_add(other.cycles_skipped);
        self.track_overruns = self.track_overruns.saturating_add(other.track_overruns);
        self.track_underruns = self.track_underruns.saturating_add(other.track_underruns);
        self.drift_dropped = self.drift_dropped.saturating_add(other.drift_dropped);
        self.drift_starved = self.drift_starved.saturating_add(other.drift_starved);
    }
}

/// Add a new port.
#[derive(Debug, Encode, Decode)]
pub struct AddPortRequest {
    /// The direction of the port to add.
    pub direction: Direction,
    /// The channel layout of the port.
    pub kind: Kind,
    /// What the port carries. **The only request that says so**; see
    /// [`Signal`] for why a port's signal is not something that can be changed
    /// afterwards.
    ///
    /// `default` so that a client built before ports carried anything but audio
    /// goes on being understood — its request says nothing here, which is
    /// exactly what [`Signal::Audio`] is spelled as.
    #[musli(default)]
    pub signal: Signal,
}

/// One of a port's configuration values, as the server now holds it.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct PortConfigUpdatedEvent {
    pub port_id: PortId,
    pub key: ConfigKey,
    pub value: Value,
}

/// One of a bus's configuration values, as the server now holds it.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct BusConfigUpdatedEvent {
    pub bus_id: BusId,
    pub key: ConfigKey,
    pub value: Value,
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
#[musli(global)]
pub struct SetPortConfigRequest {
    /// The port to configure.
    pub port_id: PortId,
    /// Which setting is being changed.
    pub key: ConfigKey,
    /// What to store against it.
    pub value: Value,
}

/// Set a port's channel layout, which is a column rather than a configuration
/// value: how wide a port is decides how much of the graph it occupies.
#[derive(Debug, Encode, Decode)]
pub struct SetPortKindRequest {
    pub port_id: PortId,
    pub kind: Kind,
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
pub struct AddBusRequest {
    /// The channel layout of the bus.
    pub kind: Kind,
    /// What the bus carries. Fixed for its life, exactly as a port's is; see
    /// [`Signal`]. A MIDI bus is a merge point — a bus with the summing taken
    /// out — and carries no fader, so nothing about it can be changed into an
    /// audio one afterwards.
    #[musli(default)]
    pub signal: Signal,
}

/// Remove a bus.
#[derive(Debug, Encode, Decode)]
pub struct RemoveBusRequest {
    /// The bus to remove.
    pub bus_id: BusId,
}

/// Rename a bus.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SetBusConfigRequest {
    /// The bus to configure.
    pub bus_id: BusId,
    /// Which setting is being changed.
    pub key: ConfigKey,
    /// What to store against it.
    pub value: Value,
}

/// Set a bus's channel layout, which is a column rather than a configuration
/// value: how wide the mix is decides what every route through it carries.
#[derive(Debug, Encode, Decode)]
pub struct SetBusKindRequest {
    pub bus_id: BusId,
    pub kind: Kind,
}

/// Remove a bus.
#[derive(Debug, Encode, Decode)]
pub struct ReorderBusRequest {
    /// The bus to remove.
    pub bus_id: BusId,
    /// Where to move the bus.
    pub delta: i32,
}

/// Add a DCA.
///
/// Carries nothing: a DCA has no channel layout to choose, because it carries no
/// signal. It is a fader and a name.
#[derive(Debug, Encode, Decode)]
pub struct AddDcaRequest;

/// Remove a DCA.
#[derive(Debug, Encode, Decode)]
pub struct RemoveDcaRequest {
    /// The DCA to remove.
    pub dca_id: DcaId,
}

/// Rename a DCA, or recolour it.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SetDcaConfigRequest {
    /// The DCA to configure.
    pub dca_id: DcaId,
    /// Which setting is being changed.
    pub key: ConfigKey,
    /// What to store against it.
    pub value: Value,
}

/// Move a DCA within the DCAs.
#[derive(Debug, Encode, Decode)]
pub struct ReorderDcaRequest {
    /// The DCA to move.
    pub dca_id: DcaId,
    /// Where to move the DCA.
    pub delta: i32,
}

/// Put a strip under a DCA, or take it back out.
///
/// One request for both directions rather than a pair, because assignment is a
/// membership rather than an action: what is being stated is where the strip
/// ends up, and a request that says so is idempotent.
#[derive(Debug, Encode, Decode)]
pub struct AssignDcaRequest {
    /// The DCA whose membership is changing.
    pub dca_id: DcaId,
    /// The strip being assigned or unassigned.
    pub target: DcaTarget,
    /// Whether the strip should be under this DCA afterwards.
    pub assigned: bool,
}

/// Designate an output port as a monitor, or stop it being one.
///
/// A monitor is where solo is heard: while anything is soloed, every monitor
/// carries the cue mix instead of whatever is normally routed into it. Only an
/// output port can be one, since a monitor is somewhere a signal leaves for.
#[derive(Debug, Encode, Decode)]
pub struct SetPortMonitorRequest {
    /// The port to update.
    pub port_id: PortId,
    /// Whether the port is a monitor.
    pub monitor: bool,
}

/// Exempt a strip from an in-place solo, or stop exempting it.
///
/// A solo-safe strip is not silenced when something else is soloed in place, and
/// is present in the cue whenever anything is soloed. Reverb returns and
/// talkback are what it is for: a channel auditioned without its return is not
/// what that channel sounds like, and a talkback that went away the moment
/// anything was soloed would go away exactly when it was needed.
///
/// One request for all four kinds of strip, keyed by [`ControlTarget`], because
/// that names exactly the things that carry a solo switch. It is deliberately
/// *not* folded into [`UpdateStateRequest`]: that one carries a fader and is
/// coalesced at knob rate, so putting a setting in it would give a stale drag
/// something more to put back.
#[derive(Debug, Encode, Decode)]
pub struct SetSoloSafeRequest {
    /// The strip to update.
    pub target: ControlTarget,
    /// Whether the strip is solo safe.
    pub solo_safe: bool,
}

/// Arm a strip for recording, or disarm it.
///
/// Half of what decides whether a take is captured; the other half is the arm on
/// each track ([`SetTrackArmRequest`]), and both have to be set. That is what
/// lets the button on the surface mean "this channel" while the tracks window
/// still decides which of the takes on it are wanted, without either surface
/// having to know about the other.
///
/// A [`TrackTarget`] rather than a [`ControlTarget`], because a DCA carries no
/// signal and so has nothing to arm. Its own request rather than a field of
/// [`UpdateStateRequest`], for the reason [`SetSoloSafeRequest`] is one: arming
/// is a setting, and a request that carries a fader is coalesced at knob rate.
///
/// **It is a proxy, not a flag of its own.** Arming a strip arms every lane
/// tapping it, and makes one — named after the strip — if there are none;
/// disarming it disarms them. What is reported back is whether any of them is
/// armed, which is where the button's light comes from. A strip carries no
/// record state anywhere: not in the database, not in a lock-free cell, and not
/// in what decides whether a take is captured.
#[derive(Debug, Encode, Decode)]
pub struct SetStripRecordRequest {
    /// The strip to arm or disarm.
    pub target: TrackTarget,
    /// Whether the lanes tapping it should be armed.
    pub record: bool,
}

/// Add a recording track bound to one strip.
///
/// The server names it, as it names every other thing it creates, and also
/// *titles* it — after the strip it taps, which is what makes arming a channel
/// that has no track yet produce something already recognisable rather than
/// `track1`.
#[derive(Debug, Encode, Decode)]
pub struct AddTrackRequest {
    /// The strip the track taps, or `None` for a lane with no tap at all —
    /// somewhere to put takes that is pointed at something later.
    pub target: Option<TrackTarget>,
    /// Where on that strip.
    ///
    /// [`Insertion::Unknown`] is replaced by the server with
    /// [`Insertion::default`], the finished signal as it leaves the strip, which
    /// is what a track wants when nobody has said otherwise. Note that it is
    /// *not* the point `Unknown` otherwise resolves to: the sentinel means "this
    /// was never written", and a caller that has genuinely not chosen is asking
    /// for the default rather than for the sentinel's own tap.
    pub insertion: Insertion,
}

/// Rename a track, or recolour it.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SetTrackConfigRequest {
    /// The track to configure.
    pub track_id: TrackId,
    /// Which setting is being changed.
    pub key: ConfigKey,
    /// What to store against it.
    pub value: Value,
}

/// Point a track at a different strip, or a different point on one.
///
/// All three together, because they are one question: where this track's signal
/// comes from and goes back to. Changing the strip without the channel fold in
/// the same breath would leave a stereo track briefly folded for a mono source.
///
/// Snippets already recorded are **not** moved or re-folded. What was captured
/// was captured somewhere, and rewriting where it came from would be the one
/// thing this feature never does to a take. They go on playing back, into
/// wherever the track now points.
#[derive(Debug, Encode, Decode)]
pub struct SetTrackTapRequest {
    /// The track to repoint.
    pub track_id: TrackId,
    /// The strip it now taps, or `None` to disconnect it from the one it was
    /// on. A detached lane keeps its takes and can be pointed at something
    /// else; see [`TrackUpdatedEvent::target`].
    pub target: Option<TrackTarget>,
    /// Where on that strip.
    pub insertion: Insertion,
    /// Which of the strip's channels reach which of the track's.
    /// [`ChannelMap::AUTO`] is the natural fold.
    pub channels: ChannelMap,
}

/// Point a track's playback somewhere other than the strip it taps.
///
/// `None` puts it back: a lane with no feed plays into its own tap, which is
/// what makes a take heard through exactly what it was recorded through and is
/// what every lane does until it is told otherwise.
#[derive(Debug, Encode, Decode)]
pub struct SetTrackFeedRequest {
    /// The track to repoint.
    pub track_id: TrackId,
    /// Where its playback is summed in, or `None` for its own tap.
    pub feed: Option<TrackFeed>,
}

/// Say what a track does with a take that does not fit where it feeds.
#[derive(Debug, Encode, Decode)]
pub struct SetTrackFoldRequest {
    /// The track to set it on.
    pub track_id: TrackId,
    /// What to do with a take whose recording is a different width.
    pub fold: Fold,
}

/// Arm a track, or disarm it.
///
/// See [`SetStripRecordRequest`] for the other half of the answer.
#[derive(Debug, Encode, Decode)]
pub struct SetTrackArmRequest {
    /// The track to arm or disarm.
    pub track_id: TrackId,
    /// Whether the track is armed.
    pub armed: bool,
}

/// Move a track's playback fader, mute it, or solo it.
///
/// All three together for the reason [`UpdateStateRequest`] carries them
/// together: they are one control, they are coalesced at knob rate, and a mute
/// that arrived without the gain beside it would restate the gain from before
/// the drag that is still in progress.
///
/// **A lane's mute and solo are the lane's own, not the tapped strip's.** They
/// used to be that strip's, on the argument that a lane plays back *into* one
/// and a second mute would be a second answer to one question. It is a different
/// question: silencing a channel takes what is live on it away as well, where
/// silencing a lane is about which of the takes are being listened to. So this
/// mutes the *playback*, at the lane's own fader, and the strip's mute is left
/// saying what it always said.
///
/// **Soloing a lane is muting the others**, and it stops there — it is a
/// question asked among lanes, where [`SoloConfig`]'s solo is asked across the
/// desk and carries dim, cue and solo safe with it. Two things called solo, and
/// the distance between them is why a lane's is applied at the lane's fader and
/// never reaches the mixer's.
#[derive(Debug, Encode, Decode)]
pub struct SetTrackStateRequest {
    /// The track to update.
    pub track_id: TrackId,
    /// A trim on playback, and the only level a lane has.
    pub gain: f32,
    /// Whether this lane's playback is silenced.
    pub muted: bool,
    /// Whether this lane is the one being listened to; every lane that is not
    /// soloed while any lane is plays nothing.
    pub soloed: bool,
}

/// Remove a track, and every take on it.
///
/// The files go too, once nothing names them. A track removed with takes still
/// on it is the only way recorded audio is ever deleted, which is why the
/// surface asks first.
#[derive(Debug, Encode, Decode)]
pub struct RemoveTrackRequest {
    /// The track to remove.
    pub track_id: TrackId,
}

/// Move a track within the tracks.
#[derive(Debug, Encode, Decode)]
pub struct ReorderTrackRequest {
    /// The track to move.
    pub track_id: TrackId,
    /// Where to move the track.
    pub delta: i32,
}

/// Slide a snippet along its lane.
///
/// Only along: a snippet cannot be dragged onto another track. What a take *is*
/// includes the strip it was captured from, and a take dropped onto another
/// lane would be a recording of one channel claiming to be a recording of
/// another.
#[derive(Debug, Encode, Decode)]
pub struct MoveSnippetRequest {
    /// The snippet to move.
    pub snippet_id: SnippetId,
    /// Where it now begins on the transport, in frames.
    pub at: u64,
    /// The lane it now sits in, or `None` to leave it where it is.
    ///
    /// A take dragged across lanes and one slid along its own are the same
    /// gesture — the hand does not change grip halfway — so they are one
    /// request rather than a move and a separate reassignment. `None` rather
    /// than restating the lane it is already in, so that the ordinary case
    /// cannot name the wrong one.
    pub track_id: Option<TrackId>,
}

/// Cut a snippet in two at a point on the transport.
///
/// Both halves go on naming the same file, at different offsets into it: the
/// recording is never rewritten, so a cut costs a row and nothing else, and a
/// cut in the wrong place is undone by removing one half and sliding the other
/// back. A cut outside the snippet does nothing rather than producing an empty
/// half.
///
/// The server names the second half, as it names everything it creates.
#[derive(Debug, Encode, Decode)]
pub struct CutSnippetRequest {
    /// The snippet to cut.
    pub snippet_id: SnippetId,
    /// Where to cut it, in frames from the start of the transport.
    pub at: u64,
}

/// Remove a snippet.
///
/// The file it named goes with it, unless another snippet still names it — which
/// is the ordinary case after a cut.
#[derive(Debug, Encode, Decode)]
pub struct RemoveSnippetRequest {
    /// The snippet to remove.
    pub snippet_id: SnippetId,
}

/// Play, stop, record or seek.
///
/// One endpoint for all four, because they are one control: they are mutually
/// exclusive edges on a single playhead, and four endpoints would be four ways
/// to arrive at a state that only one of them can be in.
#[derive(Debug, Encode, Decode)]
pub struct SetTransportRequest {
    /// What to do.
    pub command: TransportCommand,
}

/// Ask for a take's waveform, from `from` onwards.
///
/// Asked for rather than broadcast, and this is the one thing about a take that
/// is. A minute of stereo audio summarises to a couple of hundred kilobytes,
/// which is nothing beside the audio and a great deal beside every other event
/// here — pushing it on the four updates a second a take gets while it is being
/// recorded would be the wire carrying the same waveform over and over to say
/// that it had grown.
///
/// **`from` is what makes a take being recorded affordable to watch.** The lane
/// asks again every time the take grows, and asks only for the part it has not
/// got: a minute of recording costs one tail of a few hundred bytes per ask
/// rather than a summary that is a little longer every time.
///
/// Counted in buckets from the start of *this take*, not of the file it sits in.
/// After a cut both halves name one recording at different offsets, so a take is
/// only ever handed its own stretch of it — a half that drew the whole file
/// would be drawing audio it does not play.
/// Move a take up or down its lane's stack.
///
/// Where takes overlap only one can be heard, and this is what says which: the
/// top of the stack plays, and the lane draws in the same order so that what is
/// on top and what is heard are the same take.
///
/// A number of *places* rather than a place, which is the same choice a strip's
/// own reorder makes: the surface says "raise this", the server resolves it
/// against the lane as it currently stands, and two browsers pressing at once
/// cannot land on a contradiction.
#[derive(Debug, Encode, Decode)]
pub struct ReorderSnippetRequest {
    pub snippet_id: SnippetId,
    /// Places to move, positive towards the top. Past either end is refused
    /// rather than wrapped.
    pub delta: i32,
}

/// Pull one edge of a take in or out.
///
/// **Both edges are one request**, because they are one edit: a take is a
/// stretch of a recording, and moving either end of that stretch writes the same
/// three numbers. Pulling the *left* edge moves `at` and `offset` together —
/// the audio stays where it is and less of it is played — which is the whole
/// reason they cannot be sent separately: a request that moved one and not the
/// other would slide the take's audio along the timeline.
///
/// Bounded by the recording. A take may be pulled out to the whole of what was
/// recorded and no further, which is the thing the `recordings` table exists to
/// be able to answer.
#[derive(Debug, Encode, Decode)]
pub struct ResizeSnippetRequest {
    pub snippet_id: SnippetId,
    /// Where the take now begins on the transport, in frames.
    pub at: u64,
    /// Where in the recording it now starts.
    pub offset: u64,
    /// How much of the recording it now plays.
    pub len: u64,
}

/// Copy a take.
///
/// **The audio is not copied.** The new take names the same recording and plays
/// the same stretch of it; what differs is where it sits. That is the whole
/// point of a take being separate from its recording, and it is why this is a
/// request rather than something a client could assemble — the copy is a row the
/// server names.
#[derive(Debug, Encode, Decode)]
pub struct CopySnippetRequest {
    pub snippet_id: SnippetId,
    /// Where the copy begins on the transport, in frames.
    pub at: u64,
    /// The lane the copy lands in, or `None` for the one it was copied from.
    ///
    /// This is what a paste aims: a take copied from one lane is very often
    /// wanted on another, and the alternative — paste in place, then drag — is
    /// two gestures for one intention.
    pub track_id: Option<TrackId>,
}

/// Silence one take, or let it play again.
///
/// **Not an undoable edit**, unlike everything else that changes what a lane
/// plays: a mute is a switch, and the way back from one is to press it again.
/// The history is for edits that cannot be described by looking at the surface —
/// where a take was, how long it was, whether it existed at all.
#[derive(Debug, Encode, Decode)]
pub struct SetSnippetMuteRequest {
    /// The take to silence.
    pub snippet_id: SnippetId,
    /// Whether it is silenced.
    pub muted: bool,
}

/// Step back or forward through the history of take edits.
///
/// **The history is the server's**, so this carries nothing but a direction: a
/// client cannot work out what a step will do, which is exactly why it is not
/// held in one. Whatever the step turns out to be is reported *unattributed*,
/// like a creation — the browser that pressed has nothing in its model to
/// clobber and this is the only announcement it will get.
///
/// It covers takes: moving, resizing, cutting, copying and removing one, and
/// removing a lane with everything on it. Those are the edits that can lose
/// audio, and the reason the history holds a recording on the disk for as long
/// as a step could still bring it back. See `shared::Undo`.
#[derive(Debug, Encode, Decode)]
pub struct UndoRequest {
    /// `true` steps forward instead of back.
    pub redo: bool,
}

#[derive(Debug, Encode, Decode)]
pub struct SnippetPeaksRequest {
    /// The first bucket wanted, counted from the start of the take, **in
    /// buckets of the resolution below**.
    pub from: u32,
    /// One past the last bucket wanted, or `0` for the end of the take.
    ///
    /// **A lane draws the part of a take it can see**, and at five seconds
    /// across that is a sliver of an hour-long one. Without a far end, asking
    /// for a resolution fine enough to draw that sliver means being sent the
    /// whole hour at it.
    pub to: u32,
    /// The take whose waveform is wanted.
    pub snippet_id: SnippetId,
    /// The coarsest bucket the asker can draw with, in frames.
    ///
    /// **A summary is kept at several resolutions and this is which one is
    /// wanted.** A lane draws one column per pixel or so, so what it needs is
    /// decided by its zoom and by nothing else: at five seconds across a bucket
    /// of a hundred frames is a column, and at an hour across the same take
    /// wants buckets ten thousand times longer. Asking for the finest either way
    /// means a browser being sent a million buckets to throw all but two
    /// thousand of them away.
    ///
    /// The server answers with the coarsest level that is still at least this
    /// fine, and says which it gave in
    /// [`SnippetPeaksResponse::bucket`] — so a client compares the two rather
    /// than assuming, and starts again when they differ. `0` asks for the finest
    /// there is.
    pub bucket: u32,
}

/// How many frames one bucket of the **finest** waveform summary covers.
///
/// The timeline zooms to five seconds across, so on a wide screen one pixel of
/// lane is about a hundred frames at 48 kHz. Sixty-four is therefore a little
/// finer than the closest look anyone can take, which is what makes zooming in
/// stay honest: a lane folds buckets down to the columns it is drawing rather
/// than stretching a summary it has run out of.
///
/// Here rather than in the server that writes it, because **both ends have to
/// agree what resolution a request will be answered at**. A client asks in
/// buckets of the level it is about to be given, and works out which that is
/// with [`peak_bucket`] — the same arithmetic the server does. Two copies of it
/// would be a window asked for in one unit and answered in another.
pub const PEAK_BUCKET: u32 = 64;

/// How many resolutions a waveform summary is kept at.
///
/// Level `n` covers `PEAK_BUCKET << n` frames, so twelve of them reach from a
/// millisecond and a half up to about two and a half seconds a bucket — which
/// spans the whole of what the timeline zooms between (five seconds across to an
/// hour) with a level to spare at each end.
pub const PEAK_LEVELS: u32 = 12;

/// The resolution a summary is answered at for a client that wants a bucket of
/// `want` frames.
///
/// **The coarsest that is still at least as fine as asked for**, which is what
/// makes a zoomed-out lane cheap and a zoomed-in one sharp from the same
/// request. A `want` finer than [`PEAK_BUCKET`] answers the finest there is: the
/// drawing is then as good as the summary gets, which is the honest answer
/// rather than a refusal.
pub fn peak_level(want: u32) -> u32 {
    let want = u64::from(want.max(1));
    let mut level = 0;

    while level + 1 < PEAK_LEVELS && u64::from(PEAK_BUCKET) << (level + 1) <= want {
        level += 1;
    }

    level
}

/// How many frames a bucket covers at [`peak_level`] of `want`.
#[inline]
pub fn peak_bucket(want: u32) -> u32 {
    PEAK_BUCKET
        .checked_shl(peak_level(want))
        .unwrap_or(u32::MAX)
}

/// A take's waveform, from [`SnippetPeaksRequest::from`] onwards.
///
/// Empty for a take the server has no audio for, which is what a lane draws as a
/// flat block: the take is still there, still placed, and still removable.
#[derive(Debug, Encode, Decode)]
pub struct SnippetPeaksResponse {
    /// How many frames each pair covers.
    pub bucket: u32,
    /// How many channels are interleaved in the two runs below.
    pub channels: u8,
    /// Which bucket the runs below start at, counted from the start of the take.
    ///
    /// Echoed rather than assumed. A client appends what it is handed, so the two
    /// ends have to agree about where it goes: a reply that started somewhere
    /// else than was asked for — because the take was re-cut in between, say —
    /// is one to drop rather than to concatenate.
    pub first: u32,
    /// Which frame *of the recording* the first bucket below begins at.
    ///
    /// **Absolute, so the answer says what it is an answer about.** A client
    /// places a summary against the take's own `offset`, and the two are only
    /// the same thing if the take has not moved since it asked — which after a
    /// resize is exactly what it has done. Reported as a place in the recording,
    /// the arithmetic is one subtraction that cannot be stale: whatever the take
    /// now plays, this says where the drawing starts relative to it.
    ///
    /// It is also not simply the take's `offset`. A summary is stored per bucket
    /// over the whole recording, so the bucket a take starts inside began a
    /// little before the take did — up to `offset % bucket` frames — and drawing
    /// from the take's start puts the whole waveform that far to the right of
    /// the audio it summarises.
    pub origin: u64,
    /// The lowest and the highest sample in each bucket.
    ///
    /// Both rather than one absolute peak mirrored: a waveform drawn from `|p|`
    /// about the centre is symmetrical, which is a shape almost no real signal
    /// has, and asymmetry is exactly what a look at a waveform is for.
    pub min: Vec<f32>,
    pub max: Vec<f32>,
}

/// A DCA, as the server now holds it.
#[derive(Debug, Encode, Decode)]
pub struct DcaUpdatedEvent {
    /// The DCA being updated.
    pub dca_id: DcaId,
    /// The order of the DCA.
    pub order: u32,
    /// The gain every strip under it is scaled by.
    pub gain: f32,
    /// Whether the DCA is muted, which silences every strip under it.
    pub mute: bool,
    /// Whether the DCA is soloed, which is the same as soloing every strip
    /// under it.
    pub solo: bool,
    /// Whether the DCA is solo safe, which exempts every strip under it: one
    /// press to put a whole group of returns out of the way of an in-place solo.
    /// See [`SetSoloSafeRequest`].
    pub solo_safe: bool,
}

/// One of a DCA's configuration values, as the server now holds it.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct DcaConfigUpdatedEvent {
    pub dca_id: DcaId,
    pub key: ConfigKey,
    pub value: Value,
}

/// A DCA has been removed.
#[derive(Debug, Encode, Decode)]
pub struct DcaRemovedEvent {
    /// The DCA being removed.
    pub dca_id: DcaId,
}

/// Update the order of a collection of DCAs.
#[derive(Debug, Encode, Decode)]
pub struct DcasOrderedEvent {
    /// DCA orders to update.
    pub orders: Vec<(DcaId, u32)>,
}

/// One strip has been put under a DCA, or taken back out.
#[derive(Debug, Encode, Decode)]
pub struct DcaAssignedEvent {
    /// The DCA whose membership changed.
    pub dca_id: DcaId,
    /// The strip that was assigned or unassigned.
    pub target: DcaTarget,
    /// Whether the strip is under this DCA now.
    pub assigned: bool,
}

/// Enable or disable spectrum analysis for a port.
#[derive(Debug, Encode, Decode)]
pub struct SetPortAnalyzeRequest {
    /// The port to update.
    pub port_id: PortId,
    /// Whether spectrum analysis should be enabled.
    pub analyze: bool,
}

/// Enable or disable spectrum analysis for a bus.
#[derive(Debug, Encode, Decode)]
pub struct SetBusAnalyzeRequest {
    /// The bus to update.
    pub bus_id: BusId,
    /// Whether spectrum analysis should be enabled.
    pub analyze: bool,
}

/// Enable or disable spectrum analysis for one source feeding a bus.
#[derive(Debug, Encode, Decode)]
pub struct SetBusInputAnalyzeRequest {
    /// The bus the link belongs to.
    pub bus_id: BusId,
    /// The input port the link is from.
    pub from_port: PortId,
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

/// Set the pre/post-fader tap point for a bus's meter (and analyzer).
#[derive(Debug, Encode, Decode)]
pub struct SetBusMeterRequest {
    /// The bus to update.
    pub bus_id: BusId,
    /// Where the bus meter (and spectrum) taps its signal.
    pub meter: Insertion,
}

/// The quietest an input trim can be set to, in decibels.
///
/// Trim corrects a source that arrives too hot or too quiet before it reaches
/// the channel strip. It is not a second fader and it never reaches for
/// silence, so it spans a symmetric range around unity.
pub const MIN_TRIM_DB: f32 = -24.0;

/// The loudest an input trim can be set to, in decibels. See [`MIN_TRIM_DB`].
pub const MAX_TRIM_DB: f32 = 24.0;

/// [`MIN_TRIM_DB`] as a linear gain.
///
/// Written out rather than converted, because a `powf` is not a `const fn` and
/// this has to be one. The pair is what [`clamp_trim`] compares against, so it
/// is checked against the conversion in `gain.rs`, where the knob that spans
/// them lives.
// The last digit is beyond what an `f32` distinguishes, and it is written out
// all the same: this is the value of the conversion it stands for, and it is
// kept whole so it can be read against `gain.rs` rather than against a rounding.
#[allow(clippy::excessive_precision)]
pub const MIN_TRIM: f32 = 0.063_095_734;

/// [`MAX_TRIM_DB`] as a linear gain. See [`MIN_TRIM`].
pub const MAX_TRIM: f32 = 15.848_932;

/// Coerce a linear trim gain into the supported range.
///
/// A trim arriving over the wire is not trusted to be in range, or even to be a
/// number, so anything unusable becomes unity, the trim that changes nothing.
#[inline]
pub fn clamp_trim(trim: f32) -> f32 {
    if trim.is_nan() {
        return 1.0;
    }

    trim.clamp(MIN_TRIM, MAX_TRIM)
}

/// Set the input trim of a port.
#[derive(Debug, Encode, Decode)]
pub struct SetPortTrimRequest {
    /// The port to update.
    pub port_id: PortId,
    /// The trim to apply, as a linear gain in [`MIN_TRIM`]..=[`MAX_TRIM`].
    pub trim: f32,
}

/// Set which of a port's channels are inverted.
///
/// The whole set at once rather than one channel per request, for the reason
/// [`UpdateStateRequest`] carries three values: what is stored is one number,
/// and a request naming a single channel would have to be resolved against a
/// copy of the rest that the sender might no longer agree with.
#[derive(Debug, Encode, Decode)]
pub struct SetPortPolarityRequest {
    /// The port to update.
    pub port_id: PortId,
    /// The channels to invert.
    pub polarity: Polarity,
}

/// Fully left: the right channel of a stereo target is silent.
pub const MIN_BALANCE: f32 = -1.0;

/// Fully right: the left channel of a stereo target is silent.
pub const MAX_BALANCE: f32 = 1.0;

/// Coerce a balance into the supported range, centring anything unusable.
#[inline]
pub fn clamp_balance(balance: f32) -> f32 {
    if balance.is_nan() {
        return 0.0;
    }

    balance.clamp(MIN_BALANCE, MAX_BALANCE)
}

/// The gain a `balance` applies to one of the two channels it sits between.
///
/// Turning towards one side attenuates the other and leaves the side turned
/// towards at unity, so moving the control never makes the signal louder than
/// it already was. Channels beyond a stereo pair are left alone, there is no
/// meaningful "side" for them to be on.
#[inline]
pub fn balance_gain(balance: f32, channel: usize) -> f32 {
    match channel {
        0 => (1.0 - balance).min(1.0),
        1 => (1.0 + balance).min(1.0),
        _ => 1.0,
    }
}

/// Set the balance of a stereo port.
#[derive(Debug, Encode, Decode)]
pub struct SetPortBalanceRequest {
    /// The port to update.
    pub port_id: PortId,
    /// The balance to apply, in [`MIN_BALANCE`]..=[`MAX_BALANCE`].
    pub balance: f32,
}

/// Set the balance of a bus, across its own channels.
#[derive(Debug, Encode, Decode)]
pub struct SetBusBalanceRequest {
    /// The bus to update.
    pub bus_id: BusId,
    /// The balance to apply, in [`MIN_BALANCE`]..=[`MAX_BALANCE`].
    pub balance: f32,
}

/// Set the balance of one source feeding a bus.
#[derive(Debug, Encode, Decode)]
pub struct SetBusInputBalanceRequest {
    /// The bus the link belongs to.
    pub bus_id: BusId,
    /// The input port the link is from.
    pub from_port: PortId,
    /// The balance to apply, in [`MIN_BALANCE`]..=[`MAX_BALANCE`].
    pub balance: f32,
}

/// Set the pre/post-fader tap point for a bus input's meter (and its analyzer).
#[derive(Debug, Encode, Decode)]
pub struct SetBusInputMeterRequest {
    /// The bus the link belongs to.
    pub bus_id: BusId,
    /// The input port the link is from.
    pub from_port: PortId,
    /// Where the link meter (and spectrum) taps its signal.
    pub meter: Insertion,
}

/// Set which source channels feed which channels of the bus.
#[derive(Debug, Encode, Decode)]
pub struct SetBusInputChannelsRequest {
    /// The bus the link belongs to.
    pub bus_id: BusId,
    /// The input port the link is from.
    pub from_port: PortId,
    /// The channel assignment to set.
    pub channels: ChannelMap,
}

/// Set which bus channels feed which channels of a destination port.
#[derive(Debug, Encode, Decode)]
pub struct SetBusOutputChannelsRequest {
    /// The bus the link belongs to.
    pub bus_id: BusId,
    /// The output port the link is to.
    pub to_port: PortId,
    /// The channel assignment to set.
    pub channels: ChannelMap,
}

/// Set which source channels feed which channels of an output port, straight,
/// with no bus in between. See [`PortOutputUpdatedEvent`].
///
/// The whole of what a direct out is, so this makes one and breaks one: a map
/// that assigns nothing delivers nothing, exactly as it does for a bus's own
/// destination.
#[derive(Debug, Encode, Decode)]
pub struct SetPortOutputChannelsRequest {
    /// The input port the signal is taken from.
    pub from_port: PortId,
    /// The output port it is delivered to.
    pub to_port: PortId,
    /// The channel assignment to set.
    pub channels: ChannelMap,
}

/// Set the point a direct out reads its source strip at.
///
/// The same question [`SetBusInputInsertionRequest`] asks of a send, asked of
/// the link that has no bus in it; see [`DIRECT_OUT_INSERTION`] for what one
/// reads until this is sent.
#[derive(Debug, Encode, Decode)]
pub struct SetPortOutputInsertionRequest {
    /// The input port the signal is taken from.
    pub from_port: PortId,
    /// The output port it is delivered to.
    pub to_port: PortId,
    /// Where the route reads the source, relative to the source's fader.
    pub insertion: Insertion,
}

/// Set the pre/post-fader point a bus input reads its source at.
#[derive(Debug, Encode, Decode)]
pub struct SetBusInputInsertionRequest {
    /// The bus the link belongs to.
    pub bus_id: BusId,
    /// The input port the link is from.
    pub from_port: PortId,
    /// Where the route reads the source, relative to the source's fader.
    pub insertion: Insertion,
}

/// Instantiate a plugin at the end of one of a host's two chains.
#[derive(Debug, Encode, Decode)]
pub struct AddPluginRequest {
    /// The chain host to add the plugin to.
    pub host: ChainHost,
    /// Which builtin plugin to instantiate.
    pub kind: PluginKind,
    /// Which of the host's two chains to put it in.
    pub insertion: Insertion,
    /// The gap within that side's chain to put it in, addressed exactly as
    /// [`PlacePluginRequest::position`] is: an add is made from the same
    /// gaps a drop is, so the two name a place the same way. A position past
    /// the end of that side appends, which is what a request that has no
    /// opinion sends.
    pub position: u32,
}

/// Remove a plugin and everything it had configured.
#[derive(Debug, Encode, Decode)]
pub struct RemovePluginRequest {
    /// The chain host the plugin belongs to.
    pub host: ChainHost,
    /// The plugin to remove.
    pub plugin_id: PluginId,
}

/// What a drop does with the plugin it is carrying.
///
/// An enum rather than a `copy` flag because it is the whole meaning of the
/// gesture, and the two answers are not "the normal one and a variation": a
/// move leaves the source chain shorter and a copy leaves it exactly as it was,
/// which is a different edit to a different host.
/// Serialized as the word for it, like [`PluginKind`], so a wire capture says
/// which of the two a drop was without a discriminant to look up.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq)]
pub enum Transfer {
    /// Take it out of the chain it is in.
    #[musli(Text, name = "move")]
    Move,
    /// Leave it where it is and instantiate another like it. The copy is a new
    /// plugin with its own identifier, carrying every setting the original had.
    #[musli(Text, name = "copy")]
    Copy,
}

/// Put a plugin in an exact gap of an exact chain.
///
/// One request for every drop there is, because a drop is one gesture: the gaps
/// either side of a fader, the two chains of one host, and the chain of any
/// other host are all just *places*, and having a separate request for the ones
/// that happen to stay put would mean the client deciding which kind of edit it
/// had made before it could send it.
#[derive(Debug, Encode, Decode)]
pub struct PlacePluginRequest {
    /// The chain host the plugin is in now.
    pub from: ChainHost,
    /// The plugin being placed.
    pub plugin_id: PluginId,
    /// The chain host it is to end up in, which may be the one it is in.
    pub to: ChainHost,
    /// Which side of `to`'s fader to place it on.
    pub insertion: Insertion,
    /// The gap within that side's chain, addressed as it is on screen: before
    /// the dragged plugin is taken out of it, when it is coming out of that
    /// same side. This makes every visible gap an addressable destination.
    pub position: u32,
    /// Whether the plugin moves or is copied.
    pub transfer: Transfer,
}

/// Bypass or engage a plugin, leaving it in its chain either way.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginEnabledRequest {
    /// The chain host the plugin belongs to.
    pub host: ChainHost,
    /// The plugin to update.
    pub plugin_id: PluginId,
    /// Whether the plugin should process.
    pub enabled: bool,
}

/// Move a plugin between the host's pre-fader and post-fader chains.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginInsertionRequest {
    /// The chain host the plugin belongs to.
    pub host: ChainHost,
    /// The plugin to update.
    pub plugin_id: PluginId,
    /// Which chain it should sit in.
    pub insertion: Insertion,
}

/// Key a plugin's detector off another port, or off its own signal again.
///
/// Not a setting, though it looks like one from the outside. Every plugin
/// parameter is a number inside a range its descriptor declares, and this names
/// a port; giving it its own request is what keeps the descriptor honest about
/// what a parameter is.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginSidechainRequest {
    /// The chain host the plugin belongs to.
    pub host: ChainHost,
    /// The plugin to update.
    pub plugin_id: PluginId,
    /// The link to make. [`Sidechain::NONE`] breaks it, keying the plugin off
    /// its own input again, which is what every plugin does until told
    /// otherwise.
    pub sidechain: Sidechain,
}

/// Choose which of a plugin's outputs carries on down the chain it sits in.
///
/// A plugin's main output is the block it was handed, processed in place, and
/// that is what the next slot reads unless this says otherwise. Pointing the
/// chain at another output is what turns a reverb in an insert into a reverb in
/// a *send*: the slot after it sees the reverberation alone, and the signal that
/// caused it is left behind.
///
/// Separate from [`SetPluginTapRequest`] because it answers a different
/// question. This one is about the run the plugin is in; that one is about
/// leaving it.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginOutputRequest {
    /// The chain host the plugin belongs to.
    pub host: ChainHost,
    /// The plugin to update.
    pub plugin_id: PluginId,
    /// Which output continues down the chain. An index the plugin's descriptor
    /// does not declare is refused, which leaves the main output carrying on as
    /// it always did.
    pub output: u8,
}

/// Whether the chain carries on with what one plugin produced.
///
/// **On is what a plugin in a chain means**, and off is the other thing an
/// effect can be: one that runs on the signal and hands the result somewhere
/// else entirely, leaving the strip carrying what it was carrying. A reverb with
/// this off and its wet output tapped into a pair of speakers is a *send*, and
/// nothing on the strip it sits on is any wetter for it.
///
/// Not the same question as [`SetPluginOutputRequest`], which asks *which* of
/// several outputs the chain reads: that one moves what the chain carries on
/// with, this one says whether it carries on with any of it. A plugin with one
/// output has no answer to the first and the same answer to this as any other.
///
/// It is not a bypass either: the plugin runs, its detector reads, its taps
/// deliver and its analyzer draws. What changes is the one thing this names.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginInChainRequest {
    /// The chain host the plugin belongs to.
    pub host: ChainHost,
    /// The plugin to update.
    pub plugin_id: PluginId,
    /// Whether the chain carries on with what it produced.
    pub in_chain: bool,
}

/// Deliver one of a plugin's outputs to an output port, or stop delivering it.
///
/// Shaped like [`SetBusOutputChannelsRequest`], because it is the same kind of
/// edit: the link exists once it has been named, and what decides whether
/// anything actually reaches the destination is the map. [`ChannelMap::NONE`]
/// assigns nothing and so breaks the tap, exactly as unticking the last cell of
/// a bus output row does.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginTapRequest {
    /// The chain host the plugin belongs to.
    pub host: ChainHost,
    /// The plugin to update.
    pub plugin_id: PluginId,
    /// Which of the plugin's outputs is being routed.
    pub output: u8,
    /// The output port it is delivered to.
    pub to_port: PortId,
    /// Which of the plugin's channels reach which of the port's.
    pub channels: ChannelMap,
}

/// Set one of a plugin's settings.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SetPluginSettingRequest<'de> {
    /// The chain host the plugin belongs to.
    pub host: ChainHost,
    /// The plugin to update.
    pub plugin_id: PluginId,
    /// The parameter key, as named by the plugin's descriptor.
    pub key: &'de str,
    /// The value to store.
    pub value: Value,
}

/// Incrementally configure one rendered analyzer view.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SetAnalyzerSettingRequest<'de> {
    /// Browser-local identifier for the component publishing this requirement.
    pub view_id: u32,
    /// A single-target analyzer, such as the plot inside an equalizer, requests
    /// live spectrum data without changing that target's persistent RTA toggle.
    pub target: Option<SampleTarget>,
    /// Where on that target's strip to tap.
    ///
    /// The view's own, not the strip's: a plugin's analyzer has to read where
    /// the plugin sits, which is not where the strip's meter reads and does not
    /// follow it when it moves. Without this a pre-fader effect is drawn over a
    /// spectrum taken after itself, the fader and the post-fader chain, and
    /// goes silent the moment the strip is muted, though the signal it is
    /// shaping never did.
    pub insertion: Insertion,
    /// Normalized by the backend using the same structural key parser as plugin
    /// settings.
    pub key: &'de str,
    /// The requested value. Currently `bands` is an integer.
    pub value: Value,
}

/// Stop considering a rendered analyzer view's requirements.
#[derive(Debug, Encode, Decode)]
pub struct RemoveAnalyzerViewRequest {
    pub view_id: u32,
}

/// Say that a rendered view is reading what one plugin's outputs are producing.
///
/// An output nothing carries on with and nothing taps is not computed at all,
/// so its meter reads the silence it is producing — which is the honest answer
/// until somebody is looking at the bar. This is what asks for those outputs to
/// be rendered anyway, for exactly as long as something draws them: the same
/// transient per-view shape as [`SetAnalyzerSettingRequest`], because it is the
/// same kind of requirement — the picture needs the signal, and only while it
/// is on screen.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginOutViewRequest {
    /// Browser-local identifier for the component publishing this requirement.
    pub view_id: u32,
    /// The chain host the plugin belongs to.
    pub host: ChainHost,
    /// The plugin whose outputs the view is reading.
    pub plugin_id: PluginId,
}

/// Stop rendering outputs for one view's sake.
#[derive(Debug, Encode, Decode)]
pub struct RemovePluginOutViewRequest {
    pub view_id: u32,
}

/// Store one application-level JSON configuration value.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SetConfigRequest {
    /// Which setting is being stored: `layout`, or `window[0x1f]` for one
    /// window of the workspace.
    ///
    /// A [`ConfigKey`] rather than a string, so the set of names is closed and a
    /// key naming a window is *navigable*: the server keys a row by it and every
    /// reader asks [`window_of`] what it names rather than matching on text.
    pub key: ConfigKey,
    /// What is stored against it, interpreted by the component that owns the
    /// key: every one of these is a versioned envelope, decoded straight out of
    /// the value with `api::ValueExt::decode`.
    pub value: Value,
    /// Whether this is a setting for the machine or for the session the client
    /// has joined. A session setting sent by a client that has joined nothing
    /// is dropped: there is nowhere to put it.
    pub scope: ConfigScope,
}

/// Forget one application-level configuration value.
///
/// Distinct from storing an empty one: what this says is that there is no such
/// setting any more, which is what a window nobody can ever open again is. A
/// row left behind instead would be read back on the next join and put the
/// window on the workspace it was removed from.
#[derive(Debug, Encode, Decode)]
pub struct RemoveConfigRequest {
    pub key: ConfigKey,
    pub scope: ConfigScope,
}

/// Ask what one keyed table's row actually holds.
///
/// **Asked for rather than broadcast**, the way a take's waveform is and for a
/// related reason: every one of these rows is already on the wire as the typed
/// events that carry the model, and sending the stored form of them beside it
/// would be the same desk stated twice. What this answers is the question the
/// model cannot: not what livemix is doing, but what it has *written down*.
#[derive(Debug, Encode, Decode)]
pub struct RawConfigRequest {
    pub target: RawTarget,
}

/// One stored setting: the key it is keyed by, and the payload kept against it.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct RawEntry {
    pub key: ConfigKey,
    pub value: Value,
}

/// What [`RawConfigRequest`] found.
///
/// An answer for a row that is not there at all is [`Self::present`] false with
/// no entries, which is a different thing from a row with nothing written in it:
/// the first is a strip that has been removed under the window showing it, the
/// second is one whose every setting is still its default.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct RawConfigResponse {
    /// Whether the thing being asked about is still there.
    pub present: bool,
    /// Its rows, in key order.
    pub entries: Vec<RawEntry>,
}

/// Create a session.
///
/// Carries nothing: a session is named and coloured after the fact, exactly as
/// a bus is, and the server picks a name that is not already taken.
#[derive(Debug, Encode, Decode)]
pub struct AddSessionRequest;

/// The one response in the API that is not [`Empty`]: whoever made a session is
/// about to join it, and the identifier is not something they could work out
/// from the events that follow.
#[derive(Debug, Encode, Decode)]
pub struct AddSessionResponse {
    pub session_id: SessionId,
}

/// Store one of a session's configuration values: its name, or one of its two
/// colours.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SetSessionConfigRequest {
    /// The session to configure. Not necessarily the one the client is in:
    /// every session is editable from the picker.
    pub session_id: SessionId,
    /// Which setting is being changed.
    pub key: ConfigKey,
    /// What to store against it.
    pub value: Value,
}

/// Put one made thing — a mixer, a control surface — into another session.
///
/// **The one write that names a session other than the one the client is
/// looking through**, and it is deliberately not [`SetConfigRequest`] with a
/// session on it: what a client may put in somebody else's session is one
/// arrangement under an identifier the *server* settles, not any key it can
/// spell. See [`SessionItem`] for why those two things and nothing else.
///
/// A **copy** is this alone; a **move** is this and then the ordinary unmaking
/// of the one here, in that order and only if this one landed — otherwise a
/// session removed between the press and the write would take the arrangement
/// with it. Which is why there is an answer at all.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SendToSessionRequest {
    /// Where it is going. A session that is no longer there is answered rather
    /// than refused; see [`SendToSessionResponse`].
    pub session_id: SessionId,
    /// What is being sent, under the identifier it has here. That identifier is
    /// a *preference*: the session it is going to may already have one by that
    /// name — every session's shipped mixer is `mix[0x1]` — and the server
    /// draws another rather than writing over what is there.
    pub item: SessionItem,
    /// Its arrangement, exactly as the sender has it stored.
    ///
    /// Sent rather than read out of the sender's own session, so that this says
    /// the whole of what it does: nothing here looks at where the item came
    /// from, and a client sending one it has just built is doing the same thing
    /// as one sending a mixer it has had for a week.
    pub value: Value,
}

/// Where the item landed, or that it did not.
#[derive(Debug, Encode, Decode)]
pub struct SendToSessionResponse {
    /// The same kind of thing under the identifier it was actually stored as,
    /// which is the one it asked for unless that was taken.
    ///
    /// `None` when there is no such session any more, which is the answer a
    /// move has to wait for: unmaking the one here first would be an
    /// arrangement that is now nowhere.
    pub landed: Option<SessionItem>,
}

/// Remove a session, and everything it was showing with it.
#[derive(Debug, Encode, Decode)]
pub struct RemoveSessionRequest {
    /// The session to remove. [`SessionId::DEFAULT`] is refused: it is what
    /// clients in the removed session fall back to.
    pub session_id: SessionId,
}

/// Join a session, leaving whichever one the client was in.
#[derive(Debug, Encode, Decode)]
pub struct JoinSessionRequest {
    /// The session to join. A session that does not exist joins the default
    /// one instead, so a stale choice remembered by a browser still connects.
    pub session_id: SessionId,
}

/// Write the graph's forced quantum and rate now, once.
///
/// Deliberately not a configuration value: what is stored is what livemix
/// *wants* (see [`GraphConfig`]), while this is the act of imposing it. A
/// client that has enforcement switched off still needs a way to say "now", and
/// one that has it on needs a way to hand the graph back.
///
/// **Both in one request because they are one gesture.** Apply means "make the
/// clock match what is selected", and each write re-drives every driver in the
/// graph — so two requests would be two re-drives for one press, with a moment in
/// between where half of what was asked for is in force. The endpoint is still
/// named for the quantum, which is the field it started with.
#[derive(Debug, Encode, Decode)]
pub struct ForceQuantumRequest {
    /// The quantum to force, or `None` to release the graph so it negotiates
    /// its own again.
    pub quantum: Option<u32>,
    /// The rate to force, or `None` to release it likewise.
    ///
    /// `default` so that a client built before the rate could be asked for goes
    /// on being understood — its request says nothing here, which is exactly what
    /// "leave the rate alone" is spelled as.
    #[musli(default)]
    pub rate: Option<u32>,
}

/// Wait for the next thing a control surface sends, and map it onto a control.
///
/// The address itself. It was the address's *text* for a while, on the argument
/// that one spelling doing every job cannot drift from itself — which was
/// exactly backwards, since the spelling was hand-parsed at both ends and the
/// two ends drifted. See [`crate::control`].
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SetMidiLearnRequest {
    /// The control to map onto, or `None` to stop waiting.
    ///
    /// Sending another arms that one instead: somebody who right-clicks a second
    /// control has changed their mind, and two things waiting for one message is
    /// one of them getting it for reasons nobody could predict.
    #[musli(default)]
    pub control: Option<ControlAddress>,
}

/// How long an arming lasts before it lapses, in milliseconds.
///
/// Long enough to reach the hardware and move something, short enough that a
/// desk somebody walked away from is not still waiting. A control surface sends
/// a clock twenty-four times a beat, so "until something arrives" is not a
/// timeout at all — it is the next tick.
///
/// **Here rather than only on the server, because both ends have to keep it.**
/// The server checks it on the way out of an arming, which is right there and
/// wrong for a browser: nothing asks on a desk with no surface plugged in, so a
/// control armed and walked away from would go on saying it was waiting for
/// something that is never going to send anything. So the browser runs the same
/// clock over its own copy — started when it hears, a few milliseconds after the
/// server's, which is the safe direction for the two to differ in.
pub const MIDI_LEARN_TIMEOUT_MS: u64 = 30_000;

/// What livemix is waiting to learn, if anything.
///
/// Broadcast so that a browser can draw the control as waiting — and so that a
/// *second* browser can, which is the reason the arming lives on the server at
/// all. See `livemix::shared::midi`.
#[derive(Debug, Default, Clone, PartialEq, Eq, Encode, Decode)]
pub struct MidiLearnEvent {
    /// The control being learned, or `None` for nothing.
    #[musli(default)]
    pub control: Option<ControlAddress>,
}

/// Tell every MIDI destination to stop, now.
///
/// **An act rather than a setting**, which is why it carries nothing, stores
/// nothing, and is answered by no event. Livemix keeps a note of what each route
/// has left sounding and finishes it when the path closes, and this is for every
/// case that record cannot cover: a device unplugged mid-note, a message dropped
/// on a link, a synth holding something livemix never sent. So it says stop
/// unconditionally rather than releasing what it believes is playing — releasing
/// a belief that is wrong sends nothing at all, in exactly the case somebody is
/// pressing this.
#[derive(Debug, Encode, Decode)]
pub struct MidiPanicRequest;

/// Stop this server and start it again from the executable on disk.
///
/// The one way a stored setting the server acts on at *startup* is ever applied,
/// which today means the address it listens on. Deliberately a request of its
/// own rather than something writing [`ServerConfig`] implies: the browser
/// asking for it is connected through the very socket the restart closes, so it
/// has to be able to store the address, read the warning about where that leaves
/// it, and then ask, in that order, with a press in between.
///
/// The same thing the tray's Restart does, and the same thing it means: nothing
/// is reported back, because the report would have to travel down a socket that
/// is being closed.
#[derive(Debug, Encode, Decode)]
pub struct RestartRequest;

/// Show the server's log directory in its own machine's file browser.
///
/// **Asked of the server because only the server can do it.** A browser cannot
/// open a folder, and the folder is not on the browser's machine in any case —
/// livemix is reachable over the network, so "open my logs" is a request about
/// the host the mixer is running on. The path is reported in
/// [`ServerEvent::logs`] so a page that is *not* on that machine can still read
/// where to look.
///
/// Nothing is reported back beyond the request having been passed on: a file
/// browser is launched and not waited for, exactly as the tray's own entry does
/// it.
#[derive(Debug, Encode, Decode)]
pub struct OpenLogsRequest;

/// How serious one line of the log is.
///
/// **Ordered by severity, most severe first**, so "at least this serious" is one
/// comparison (`entry.level <= chosen`) rather than a table. That is the
/// opposite of `tracing::Level`'s own ordering, which puts `TRACE` lowest
/// because it orders by *verbosity*; the filter a reader sets is about severity,
/// and the type it is compared with should say so.
///
/// No `Unknown` sentinel, unlike the enums stored in a column: nothing writes
/// one of these down. A level is read off a `tracing` event and put straight on
/// the wire, so there is no row that could come back holding a level this build
/// has never heard of.
#[derive(Debug, Default, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LogLevel {
    #[musli(Text, name = "error")]
    Error,
    #[musli(Text, name = "warn")]
    Warn,
    #[musli(Text, name = "info")]
    #[default]
    Info,
    #[musli(Text, name = "debug")]
    Debug,
    #[musli(Text, name = "trace")]
    Trace,
}

impl LogLevel {
    /// Every level, most serious first, which is the order a filter offers them
    /// in: the answers below one are the ones it also lets through.
    pub const ALL: [LogLevel; 5] = [
        LogLevel::Error,
        LogLevel::Warn,
        LogLevel::Info,
        LogLevel::Debug,
        LogLevel::Trace,
    ];

    /// What this level is called where a name is wanted rather than a
    /// translation: the `data-level` a browser test reads, and the word the
    /// stylesheet colours a row by.
    ///
    /// The same spelling as the wire name, and deliberately not a translated
    /// one — `WARN` is what the log file says and what everything that reads a
    /// log expects.
    pub const fn key(self) -> &'static str {
        match self {
            LogLevel::Error => "error",
            LogLevel::Warn => "warn",
            LogLevel::Info => "info",
            LogLevel::Debug => "debug",
            LogLevel::Trace => "trace",
        }
    }
}

/// One line the running server has logged.
///
/// The same four things a line in the log file carries — when, how serious,
/// which part of livemix said it, and what it said — because a page showing
/// anything else would be a second, disagreeing account of the same run.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct LogEntry {
    /// Where this line falls in the run, counted from one.
    ///
    /// **What a client asks *after*.** Not the timestamp: two lines can share a
    /// millisecond, and a clock that steps backwards would then hide whatever it
    /// stepped over.
    pub seq: u64,
    /// When it was logged, in milliseconds since the Unix epoch.
    ///
    /// The server's clock, since it is the server's log. Rendered in the
    /// reader's own zone by the browser, which is the one end that knows what
    /// that is.
    pub at: u64,
    pub level: LogLevel,
    /// Which part of livemix said it: `livemix::audio`, `livemix::web`. The
    /// `tracing` target, which is also what `RUST_LOG` names.
    pub target: String,
    /// The line itself, with any fields the event carried appended to it.
    pub message: String,
}

/// Ask for whatever the running server has logged since [`LogsRequest::after`].
///
/// **Asked for rather than broadcast**, like a take's waveform and unlike
/// everything that makes up the model. Two reasons, and the second is the one
/// that settles it:
///
/// - Nobody is reading the log most of the time, and a line pushed to every
///   connected browser to be dropped is the wire carrying a diagnostic nothing
///   asked about.
/// - **A broadcast log can feed itself.** Sending to a socket is something that
///   can fail, and a failure is something livemix logs; a log line that causes a
///   send would then cause a line. Polling breaks that: what a poll writes lands
///   in the ring for the *next* poll, and the next poll happens because a timer
///   said so rather than because a line was written.
#[derive(Debug, Encode, Decode)]
pub struct LogsRequest {
    /// The last sequence the asker already holds; `0` for everything kept.
    pub after: u64,
}

/// The tail of the log, and what is no longer in it.
#[derive(Debug, Default, Encode, Decode)]
pub struct LogsResponse {
    /// Every kept line after the sequence asked for, oldest first.
    pub entries: Vec<LogEntry>,
    /// How many lines after that sequence the server no longer keeps.
    ///
    /// The ring is a tail; the file is the whole run. This is the difference,
    /// and it is what lets a page say so rather than quietly beginning
    /// mid-sentence. Asking from `0` answers with everything this run has
    /// already rotated out.
    pub missed: u64,
    /// The sequence this run has reached — one past its newest line.
    ///
    /// Reported even when nothing is being sent, because it is what tells a
    /// **restarted server** from a quiet one: a client whose `after` is beyond
    /// this is holding another process's log and starts over. Nothing else
    /// says so — a reconnect looks the same either way.
    pub next: u64,
}

/// How many bytes of one message are kept.
///
/// Everything a surface sends is three bytes or fewer, so this only ever bites
/// on a sysex — a dump that can run to kilobytes, of which the head is what
/// somebody comparing against a manual reads. The true length rides along
/// ([`MidiEvent::len`]), so a truncated message says it is one rather than
/// quietly reading as a short one.
pub const MIDI_EVENT_BYTES: usize = 16;

/// One MIDI message a device on this desk sent.
///
/// The bytes and not a reading of them: what a monitor is *for* is being
/// believed, and a line that had already been interpreted on the way here would
/// be one where a fault in the interpreting is invisible. [`MidiMessage::read`]
/// is what turns them into a line, and the server folds the same messages
/// through the same function — see [`MidiSource::state`].
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct MidiEvent {
    /// Where this message falls in the run, counted from one. What a client
    /// asks *after*, for the reason [`LogEntry::seq`] is.
    pub seq: u64,
    /// When it arrived, in milliseconds since the Unix epoch — the server's
    /// clock, rendered in the reader's zone by the browser.
    pub at: u64,
    /// Which device sent it. **The desk's own name for it**, so a device on
    /// another machine that this desk subscribes to is a source here exactly as
    /// a local one is; see `Subscription::local`.
    pub device: MidiDeviceId,
    /// The message, up to [`MIDI_EVENT_BYTES`] of it.
    pub data: Vec<u8>,
    /// How long it actually was, which is [`MidiEvent::data`]'s length for
    /// everything but a truncated sysex.
    pub len: u32,
}

/// What one control of one source is doing now.
///
/// The last message that named it, folded — so a knob's row is where the knob
/// is, and a key's row says whether it is still down.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct MidiState {
    pub control: MidiControl,
    /// Where it is. `0..=127`, or `0..=16383` about [`BEND_CENTRE`] for a bend.
    pub value: i32,
    /// Whether it is down. Only ever true of a note; see
    /// [`MidiMessage::Voice::held`].
    pub held: bool,
    /// When it last moved.
    pub at: u64,
}

/// One source, and what it is doing.
///
/// **A source is a device rather than a port or a cable**: it is what a mapping
/// is learned against and what the settings page names, which is the only
/// grouping a person can act on.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct MidiSource {
    pub device: MidiDeviceId,
    /// What to call it, resolved by the server: the same answer
    /// [`MidiDevice::label`] gives, so a source that is no longer a named
    /// device still says which one it was.
    pub label: String,
    /// How many messages it has sent this run, including the ones that have
    /// rolled out of the log.
    pub count: u64,
    /// When it last said anything.
    pub at: u64,
    /// Every control it has touched, in control order rather than in the order
    /// they were touched: a table that reordered itself as a surface was played
    /// is one nobody can read a value off.
    pub state: Vec<MidiState>,
}

/// Ask for whatever a device has sent since [`MidiMonitorRequest::after`].
///
/// **Asked for rather than broadcast**, exactly like [`LogsRequest`] and for the
/// first of its two reasons: nobody is watching MIDI traffic most of the time,
/// and a surface with a clock on it sends twenty-four messages a beat that every
/// connected browser would then be handed to drop. The self-feeding argument is
/// the log's alone — a message is something a *device* sent, so nothing here can
/// cause one.
#[derive(Debug, Encode, Decode)]
pub struct MidiMonitorRequest {
    /// The last sequence the asker already holds; `0` for everything kept.
    pub after: u64,
}

/// Throw away everything the desk has kept about what its devices have sent.
///
/// **Asked of the desk rather than done in the window, because that is where
/// the log lives.** A window that cleared only itself would fill straight back
/// up from the ring on the next poll, and a second window would never have
/// noticed — so the only clear that means anything is the desk's own.
///
/// A clear is not a roll: what it throws away was thrown away on purpose, so
/// [`MidiMonitorResponse::missed`] must not go on to report it as messages the
/// desk could no longer keep. That is what the answer below is for.
#[derive(Debug, Encode, Decode)]
pub struct ClearMidiMonitorRequest;

/// Where the desk's numbering stands now that it is keeping nothing.
///
/// **Answered rather than assumed**, so the window can start asking from here
/// instead of from `0`. Asking from `0` again would be asking for everything
/// kept — which is nothing, correctly — but it would also make
/// [`MidiMonitorResponse::missed`] the whole run, and the window would announce
/// that it had missed every message the user had just deliberately discarded.
///
/// **That is the second instance of one mistake, and the pair is worth
/// knowing.** The first is on the desk's side: `missed` was once derived from
/// the ring's length, which reported a deliberately dropped device's messages
/// as ones the desk could no longer keep (`livemix`'s `Monitor::oldest`). Both
/// come from the same slip — reading *gone* as *lost* — and in a subsystem
/// whose whole claim is that it can be believed, a window crying missed over
/// something the user chose is the one failure it cannot afford.
#[derive(Debug, Default, Encode, Decode)]
pub struct ClearMidiMonitorResponse {
    /// The sequence the next message will take.
    pub next: u64,
}

/// What has been sent, and what is being sent.
///
/// Both halves in one answer rather than two requests, because they are one
/// fold of one stream: a window that asked separately could draw a knob at a
/// value the log beside it has not reached.
#[derive(Debug, Default, Encode, Decode)]
pub struct MidiMonitorResponse {
    /// Every kept message after the sequence asked for, oldest first.
    pub events: Vec<MidiEvent>,
    /// Every source that has said anything this run, whether or not it said any
    /// of it recently — a surface that has gone quiet is exactly what somebody
    /// opens this window to find out about.
    pub sources: Vec<MidiSource>,
    /// How many messages after that sequence the server no longer keeps; see
    /// [`LogsResponse::missed`].
    pub missed: u64,
    /// The sequence this run has reached, which is also what tells a restarted
    /// server from a quiet one; see [`LogsResponse::next`].
    pub next: u64,
}

/// Where this server is listening, and what it could listen on instead.
///
/// Where one link to another livemix stands.
///
/// **One word for it, and one set of words everywhere it is drawn.** The failure
/// this exists to prevent is exactly the drift: a routing matrix that goes on
/// drawing a peer's cells as though they were live while the settings page has
/// known for a minute that the link is down is a mixer lying about where the
/// signal is going.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, tag = "type", name_all = "kebab-case")]
pub enum PeerState {
    /// Trying, and it may yet work. Where a link starts, and where it goes back
    /// to whenever one that was up drops.
    #[default]
    Connecting,
    /// Up, and speaking a version both ends agreed on.
    Connected,
    /// Not reachable. **Comes back on its own**: the network is out, or the far
    /// end is not running yet, and neither wants anybody's attention.
    Down,
    /// Turned away, and it will not come right by waiting.
    ///
    /// Separate from [`PeerState::Down`] deliberately. A version mismatch or a
    /// bad key never resolves itself, and a single "not connected" makes it look
    /// like a network that is merely out for as long as somebody is willing to
    /// wait for it.
    Refused,
}

impl PeerState {
    /// A short, stable word for it — what a browser test reaches for, and what a
    /// stylesheet colours by. Not what a person reads: that is localised.
    pub fn short(self) -> &'static str {
        match self {
            PeerState::Connecting => "connecting",
            PeerState::Connected => "connected",
            PeerState::Down => "down",
            PeerState::Refused => "refused",
        }
    }
}

/// Where every configured link stands.
///
/// One event carrying all of them rather than one per peer, because they are
/// drawn as a set: a page listing four links reads them together, and four
/// messages to say one of them moved is four renders of the same list.
#[derive(Debug, Default, Clone, PartialEq, Eq, Encode, Decode)]
pub struct PeersEvent {
    pub peers: Vec<PeerLink>,
}

/// Where one configured link stands, and how it is carrying.
///
/// Two questions rather than one, because they fail differently: a link that is
/// *down* is not carrying at all, and one that is up but not on the fast path is
/// carrying perfectly well over the socket the browser uses. Folding the second
/// into [`PeerState`] would make an optimisation look like a fault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct PeerLink {
    pub id: PeerId,
    pub state: PeerState,
    /// Whether signal is going over datagrams rather than over the control
    /// socket.
    ///
    /// **Said, because the failure it reports is silent.** A link that asked for
    /// the fast path and found nothing arriving goes back to the ordinary one
    /// and carries on working — which is the right thing to do and exactly the
    /// sort of thing somebody would otherwise spend an evening not noticing.
    pub fast: bool,
    /// What this link has lost since it came up.
    ///
    /// Said for the same reason [`PeerLink::fast`] is, and more so: a link
    /// dropping signal *works*. It carries most of what it is given, and the
    /// part it does not arrives as a note that never sounded or a fader that
    /// jumped — which reads as a desk behaving strangely rather than as a
    /// network losing packets, and is the difference between an evening spent
    /// on the wire and one spent on the mix.
    pub faults: PeerFaults,
}

/// What one link has failed to carry, counted since the conversation began.
///
/// **Since the conversation, not since the process.** A link that drops and
/// comes back is a new conversation and starts from nothing: carrying a count
/// across a reconnection would report a fault that a person has already fixed.
///
/// Three numbers rather than one, because they are three different faults with
/// three different answers — the wire, the ordering, and this machine.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct PeerFaults {
    /// Runs that never arrived.
    ///
    /// The network lost them. On the control socket this cannot happen at all,
    /// so anything here at all is worth reading.
    pub lost: u64,
    /// Runs that arrived after a later one had already been played.
    ///
    /// Told apart from [`PeerFaults::lost`] because the answer is different:
    /// signal that is merely late is what a jitter buffer is *for*, and a link
    /// showing this and nothing else is one asking for a depth rather than one
    /// on a failing wire. See `network::jitter`.
    pub late: u64,
    /// Signal that arrived and was not played.
    ///
    /// Not the network's fault and not the far end's: it crossed. Either the
    /// handover to the audio thread filled up, or a feed threw blocks away to
    /// catch up with a backlog — which are the same fault told from the two
    /// sides of that handover, and both mean this desk did not keep up with
    /// what it was sent.
    ///
    /// Counted apart from the other two so that a fault here is not an evening
    /// spent looking at a wire that was carrying perfectly.
    pub dropped: u64,
}

impl PeerFaults {
    /// Whether there is anything here to say.
    ///
    /// What decides whether a link is drawn with a badge at all: every link
    /// carries a count, and one on all of them would say nothing.
    #[inline]
    pub fn any(&self) -> bool {
        self.lost > 0 || self.late > 0 || self.dropped > 0
    }

    /// Everything that did not arrive or was not taken, as one number.
    ///
    /// For the badge, which has room for a number and not for three. The
    /// breakdown is what the hint is for.
    #[inline]
    pub fn total(&self) -> u64 {
        self.lost
            .saturating_add(self.late)
            .saturating_add(self.dropped)
    }
}

/// Reported rather than derived from the stored setting, and reported in three
/// parts, because those are three different questions: what is *in force*, what
/// this process was *launched* with, and what this machine can be reached *at*.
/// A client that only knew the stored row could not tell a setting that has been
/// applied from one that is waiting for a restart.
#[derive(Debug, Default, Clone, PartialEq, Eq, Encode, Decode)]
pub struct ServerEvent {
    /// The address actually bound, as the operating system resolved it. This is
    /// where the port chosen by [`Bind::RANDOM`] can finally be read.
    pub bound: String,
    /// The bind configuration this process started from: the stored setting if
    /// there was one, and otherwise nothing, meaning `--bind` stood.
    ///
    /// **What this process was launched with, which is no longer the same as
    /// what is in force.** The address moves while livemix runs now, so this is
    /// only history — useful for saying what a restart would go back to, and the
    /// wrong thing to compare a stored setting against. See
    /// [`ServerEvent::binding`].
    pub launched: Option<Bind>,
    /// The bind configuration actually in force, or `None` where nothing is
    /// stored and `--bind` still stands.
    ///
    /// **What a stored setting is compared against to answer "is this in force
    /// yet".** Comparing against [`ServerEvent::launched`] would report every
    /// address as pending once one had been moved to, since that is fixed at
    /// startup; comparing against [`ServerEvent::bound`] would compare a host
    /// name with the address it resolved to and report `localhost` as pending
    /// forever. This is the setting itself, said back once it has been honoured.
    ///
    /// It lags the stored row exactly when the move did not work: an address
    /// that could not be bound leaves this at the one still being served, which
    /// is how a page knows to say the change did not take.
    #[musli(default)]
    pub binding: Option<Bind>,
    /// Every address this machine has, so that choosing one is picking from a
    /// list rather than knowing what to type.
    pub addresses: Vec<ServerAddress>,
    /// Whether this machine is running as a satellite, as it actually started.
    ///
    /// In force rather than stored, for the reason [`ServerEvent::launched`] is:
    /// a client that only knew the row could not tell a setting that has been
    /// applied from one that is waiting for a restart.
    pub satellite: bool,
    /// Where this server writes its log, or `None` where it has nowhere to.
    ///
    /// Reported rather than known, for the reason [`TransportEvent::directory`]
    /// is: the path is whatever the platform hands this user, and the browser
    /// may not even be on the same machine. Shown so it can be read and typed
    /// somewhere else; [`OpenLogsRequest`] is what opens it where it is.
    pub logs: Option<String>,
    /// The port datagrams are actually being taken on, or `None` for a machine
    /// taking none.
    ///
    /// **In force rather than stored, which is the whole reason it is here** and
    /// not read off `PeerConfig` like the rest of that setting. The two agree
    /// almost always and disagree in exactly the case worth saying out loud: a
    /// port already spoken for, or an address this machine does not have, leaves
    /// the row saying one thing and this saying `None`.
    ///
    /// That case used to be impossible to reach without a restart, so nothing
    /// needed to report it. Now that the socket is opened when the setting is,
    /// a machine can sit with UDP switched on and nothing listening, and without
    /// this it would look exactly like one that is working. See
    /// `livemix::network::taking`.
    #[musli(default)]
    pub datagrams: Option<u16>,
}

/// One address this machine can be reached at.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct ServerAddress {
    /// The interface it belongs to, as the system names it: `lo`, `wlan0`.
    pub name: String,
    /// The address itself, in the form [`Bind::host`] takes: no brackets around
    /// an IPv6 literal, since those belong to the text form and not to the
    /// address.
    pub address: String,
    /// Whether binding here keeps livemix off the network. Answered by the
    /// server, off the address itself, so that it is decided the same way
    /// [`Bind::is_local`] decides it.
    pub loopback: bool,
}

/// Install or remove livemix's autostart entry.
///
/// Deliberately not a configuration value, for the same reason a forced quantum
/// is not: what autostart looks like belongs to the desktop rather than to
/// livemix, and anything else may change it. Storing a copy would only give the
/// two something to disagree about, so it is asked for here and reported back in
/// [`AutostartEvent`] once the platform has been made to match.
#[derive(Debug, Encode, Decode)]
pub struct SetAutostartRequest {
    /// Whether livemix should start with the desktop session.
    pub enabled: bool,
}

/// Whether livemix starts with the desktop session, as the platform currently
/// has it.
///
/// Re-read rather than remembered, so a user who unticks livemix in their
/// desktop's own startup settings sees it turn off here too.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct AutostartEvent {
    /// Whether this server can change it at all: false on a platform with no
    /// mechanism, and on a server which was not told how to relaunch itself.
    /// The toggle is worth hiding rather than disabling when this is false.
    pub supported: bool,
    /// Whether livemix is currently set to start with the session.
    pub enabled: bool,
}

/// How livemix's audio thread came by the priority it is running at.
///
/// Reported rather than stored, for the same reason [`AutostartEvent`] is: what a
/// thread is actually scheduled as depends on how the machine was set up, so it is
/// something to read back rather than something a browser can know from what it
/// asked for.
///
/// The two grants are told apart because they are different facts about the
/// machine (one says the kernel was willing, the other says it was not and
/// something else vouched for us), and that is the first thing worth knowing
/// when a cycle is late on one desk and not another.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, tag = "type")]
pub enum Realtime {
    /// Ordinary scheduling, because nothing asked for anything else.
    #[default]
    #[musli(Text, name = "normal")]
    Normal,
    /// The kernel granted it outright, which is what a machine with `rtprio` in
    /// its limits does.
    #[musli(Text, name = "direct")]
    Direct,
    /// rtkit granted it on livemix's behalf, which is the route left when the
    /// kernel refuses.
    #[musli(Text, name = "rtkit")]
    Rtkit,
    /// It was asked for and nothing would grant it, so the audio thread is
    /// running at ordinary priority after all.
    ///
    /// Deliberately not [`Normal`][Self::Normal]: the two sound identical and are
    /// opposite answers to whether this is how it was meant to be, which is the
    /// whole of what a client draws here.
    #[musli(Text, name = "denied")]
    Denied,
    /// MMCSS took the audio thread into its `Pro Audio` task at the critical
    /// band, which is the Windows answer and is not a priority number.
    ///
    /// **Its own reading because it is a different promise.** The two grants
    /// above say the kernel put the thread at the front of a queue; this says the
    /// scheduler has undertaken to *serve* that queue — a guaranteed share of
    /// each period rather than a place in line for it. Which of the two livemix
    /// has is the first thing worth knowing when a cycle is late.
    #[musli(Text, name = "pro-audio")]
    ProAudio,
}

/// What the graph clock is doing, and what the daemon's settings say it may do.
///
/// Every field is optional because every one of them is something we were told
/// rather than something we know: livemix has run no cycle before its first
/// one, and the daemon's settings are unknown until its `settings` object has
/// been bound.
///
/// Livemix's own audio thread is reported here too. It is not the daemon's
/// business, but it is read in exactly the same breath (the buffer size and
/// whether the thread can hold it are one question asked twice), and it moves
/// as rarely, which is what makes this the message to carry it.
#[derive(Debug, Default, Clone, PartialEq, Eq, Encode, Decode)]
pub struct GraphClockEvent {
    /// Frames per cycle the graph is actually running, as of the last cycle.
    pub quantum: Option<u32>,
    /// The rate the graph is actually running at, in Hz.
    pub rate: Option<u32>,
    /// The sample format livemix's own ports negotiated, e.g. `F32P`.
    pub format: Option<String>,
    /// `clock.quantum`, what drivers settle on when nothing constrains them.
    pub default_quantum: Option<u32>,
    /// `clock.rate`, the rate they settle on likewise.
    pub default_rate: Option<u32>,
    /// `clock.force-quantum`, with PipeWire's zero-means-nothing collapsed into
    /// `None`: the quantum the whole graph is currently pinned to, if any.
    pub forced_quantum: Option<u32>,
    /// `clock.force-rate`, collapsed the same way.
    pub forced_rate: Option<u32>,
    /// `clock.min-quantum`, the floor a negotiated quantum is held to.
    pub min_quantum: Option<u32>,
    /// `clock.max-quantum`, the ceiling it is held to.
    pub max_quantum: Option<u32>,
    /// `clock.quantum-limit`, the largest quantum the daemon will run at all.
    ///
    /// **Every reading above this one is a graph's**, which is to say a daemon's
    /// answer about a size the whole machine shares. A backend that opens its own
    /// devices leaves them unset and answers per endpoint instead, on that
    /// endpoint's own node — see [`graph::period`], and [`GraphNode::periods`],
    /// which is the shape a picker reads them in. It used to fill them from
    /// whichever endpoint the cycle happened to be paced by, so a client was told
    /// one device's range and default as though they were the machine's.
    pub quantum_limit: Option<u32>,
    /// Whether the daemon's settings can be written: false until its `settings`
    /// object has been bound, and while it cannot be, nothing can be enforced.
    pub writable: bool,
    /// Whether this platform has any way to raise the audio thread's priority.
    /// False is worth *hiding* the switch rather than disabling it, exactly as
    /// [`AutostartEvent::supported`] is.
    pub realtime_supported: bool,
    /// Whether livemix is currently asking for realtime, which is the stored
    /// setting resolved against how the server was launched.
    ///
    /// This is what a switch draws from, not [`GraphConfig::realtime`]: the stored
    /// value has a third state meaning "whatever the process was started as", and
    /// resolving it is the server's job rather than something every client has to
    /// be told the launch arguments in order to do.
    pub realtime_wanted: bool,
    /// How the audio thread`s priority was actually come by, which is not the
    /// same question as what was asked for. A mixer on a machine with no realtime
    /// to give reports [`Realtime::Denied`] while still wanting it.
    pub realtime: Realtime,
    /// Every audio backend livemix knows, and what this machine can do with each.
    ///
    /// **All of them, including the ones this build has no code for.** A list
    /// that hid those would mean something different on every machine, and a
    /// settings page could not tell "not in this build" from "not offered".
    pub backends: Vec<AudioBackendStatus>,
    /// Which backend livemix means to run: the stored setting resolved against
    /// how the server was launched.
    ///
    /// What a chooser draws from, for the same reason [`GraphClockEvent::realtime_wanted`]
    /// is: the stored value has a third state meaning "whatever the process was
    /// started as", and resolving it is the server`s job.
    pub backend_wanted: Option<AudioBackendKind>,
    /// Which backend is actually running, or `None` when none is.
    ///
    /// **Wanted and running disagreeing is the error state worth drawing.** It
    /// means the setting names something that will not start — a daemon that is
    /// down, or a backend this build does not have — and the setting is kept
    /// rather than corrected, so the page has to say so.
    pub backend: Option<AudioBackendKind>,
}

/// A plugin has been added, moved, or otherwise changed structurally.
///
/// Carries the whole instance rather than a delta: an instance is small, and a
/// client that has just connected needs the same message as one that has been
/// watching all along.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct PluginUpdatedEvent {
    /// The chain host the plugin belongs to.
    pub host: ChainHost,
    /// The plugin identifier.
    pub id: PluginId,
    /// Which builtin plugin this is.
    pub kind: PluginKind,
    /// Which of the host's two chains it sits in.
    pub insertion: Insertion,
    /// Its position within that chain.
    pub order: u32,
    /// Whether it processes, as opposed to being bypassed in place.
    pub enabled: bool,
    /// Every setting it has stored, keyed by parameter key. A parameter that
    /// has never been touched is absent, and the client falls back to the
    /// descriptor's default.
    pub settings: Vec<(String, Value)>,
    /// Where its detector reads, if it has been keyed off another strip.
    /// [`Sidechain::NONE`] is the ordinary case: it detects off its own input.
    pub sidechain: Sidechain,
    /// Which of its outputs carries on down the chain. `0`, the main output, is
    /// the ordinary case.
    pub output: u8,
    /// Whether the chain carries on with what it produced at all. See
    /// [`SetPluginInChainRequest`].
    ///
    /// **Defaulted, and defaulted to `true`**: a plugin is in the chain it is
    /// in, so an event from a build that did not carry this says exactly what an
    /// ordinary one says.
    #[musli(default = in_chain, skip_encoding_if = is_in_chain)]
    pub in_chain: bool,
    /// Every output of it that is delivered somewhere, in no particular order.
    /// Usually empty.
    pub taps: Vec<PluginTap>,
}

/// What [`PluginUpdatedEvent::in_chain`] is when nobody has said otherwise.
fn in_chain() -> bool {
    true
}

fn is_in_chain(in_chain: &bool) -> bool {
    *in_chain
}

/// A plugin has been removed.
#[derive(Debug, Encode, Decode)]
pub struct PluginRemovedEvent {
    /// The chain host the plugin belonged to.
    pub host: ChainHost,
    /// The plugin identifier.
    pub id: PluginId,
}

/// An application-level JSON configuration value was loaded or changed.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct ConfigUpdatedEvent {
    /// Which setting this is. See [`SetConfigRequest::key`].
    pub key: ConfigKey,
    /// What is stored against it; see [`SetConfigRequest::value`].
    pub value: Value,
    /// Which set of settings this belongs to. A session value is only ever sent
    /// to clients that have joined the session it came from, so it names no
    /// session of its own.
    pub scope: ConfigScope,
}

/// An application-level configuration value is gone.
///
/// The counterpart of [`ConfigUpdatedEvent`], and it has to be one: a client
/// holds these decoded, so a value that is simply never mentioned again would go
/// on being the last thing it was told.
#[derive(Debug, Encode, Decode)]
pub struct ConfigRemovedEvent {
    pub key: ConfigKey,
    pub scope: ConfigScope,
}

/// A session exists, or has been created.
///
/// Carries nothing but the identifier: a session has no columns, only the
/// configuration values that follow it, exactly as a port's name and colours
/// follow the port.
#[derive(Debug, Encode, Decode)]
pub struct SessionUpdatedEvent {
    pub session_id: SessionId,
}

/// One of a session's configuration values, as the server now holds it.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SessionConfigUpdatedEvent {
    pub session_id: SessionId,
    pub key: ConfigKey,
    pub value: Value,
}

/// A session has been removed. Any client that was in it has been moved to
/// [`SessionId::DEFAULT`] and told so with its own [`SessionJoinedEvent`].
#[derive(Debug, Encode, Decode)]
pub struct SessionRemovedEvent {
    pub session_id: SessionId,
}

/// The receiving client is now in this session.
///
/// Everything the session was showing follows as [`ConfigUpdatedEvent`]s at
/// [`ConfigScope::Session`], so a client discards the session settings it holds
/// when this arrives rather than trying to work out which of them still apply.
#[derive(Debug, Encode, Decode)]
pub struct SessionJoinedEvent {
    pub session_id: SessionId,
}

/// How many clients are in each session.
///
/// One entry per session that has anyone in it; a session nobody has joined is
/// simply absent rather than present with a zero.
#[derive(Debug, Encode, Decode)]
pub struct SessionsPresenceEvent {
    pub counts: Vec<(SessionId, u32)>,
}

/// What a dynamics plugin is doing to the signal right now, for the transfer
/// curve's operating point.
#[derive(Debug, Default, Clone, Copy, Encode, Decode)]
pub struct PluginLevels {
    /// The peak of the audio entering the plugin, in dBFS.
    ///
    /// The audio on its way past, never the detector. The two are the same
    /// signal until a sidechain is routed, and a meter that quietly showed the
    /// key instead would be wrong exactly when the routing is worth looking at.
    pub input: f32,
    /// The peak of the audio leaving it, in dBFS.
    pub output: f32,
    /// The level the detector reached, in dBFS: the key when one is routed, and
    /// the plugin's own input when it is not.
    ///
    /// Where the plugin is sitting along its transfer curve, so it is what the
    /// operating point is plotted at: the curve is a function of this and of
    /// nothing else.
    pub detector: f32,
    /// How much gain the plugin is applying, in decibels. Negative for a
    /// compressor reducing, negative for an expander attenuating, zero at rest.
    pub reduction: f32,
}

/// Add a persistent link between a livemix port and an external PipeWire port.
#[derive(Debug, Encode, Decode)]
pub struct AddGraphLinkRequest {
    /// The livemix port to link.
    pub port: PortId,
    /// Which channel of that port to link; `0` for a mono port.
    pub channel: u32,
    /// What to connect it to, as a rule over the properties of a graph port and
    /// the node that owns it.
    pub rule: Rule,
}

/// Change what an existing graph link is looking for.
///
/// Its own request rather than a field of an update that also carries the
/// enabled flag: a rule is typed, and a request that carried both would let a
/// keystroke in flight put back a switch somebody else had just moved.
#[derive(Debug, Encode, Decode)]
pub struct SetGraphLinkRuleRequest {
    /// The graph link to re-aim.
    pub id: GraphLinkId,
    /// What it should now be looking for.
    pub rule: Rule,
}

/// Remove a persistent graph link.
#[derive(Debug, Encode, Decode)]
pub struct RemoveGraphLinkRequest {
    /// The graph link to remove.
    pub id: GraphLinkId,
}

/// Take down every link this rule made and ask for them again.
///
/// **Nothing about the rule changes**, which is what makes it a separate
/// request rather than a restatement of the rule: what is being said is that
/// what livemix believes it wired is not what is wired, and the way to settle
/// that is to forget the belief. The daemon can refuse a link — a node
/// suspended mid-reconfigure, ports that have not settled — and until it says
/// so there is no way to tell a link that was refused from one on its way, so
/// there has to be a way to ask again by hand. Deleting the rule and writing it
/// out again is what that took.
#[derive(Debug, Encode, Decode)]
pub struct ReapplyGraphLinkRequest {
    /// The graph link to wire again.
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
    /// Which channel of that port the link is attached to; `0` for a mono port.
    pub channel: u32,
    /// The direction of the livemix port.
    pub direction: Direction,
    /// What this link is looking for.
    pub rule: Rule,
    /// Whether the link is active.
    pub enabled: bool,
}

/// A graph link has been removed.
#[derive(Debug, Encode, Decode)]
pub struct GraphLinkRemovedEvent {
    /// The graph link identifier.
    pub id: GraphLinkId,
}

/// A link somebody else made, joining one channel of a livemix port to a port
/// out in the graph.
///
/// **Three words for three things, and they are not the same thing.** A *graph
/// link* is a rule livemix keeps ([`GraphLinkConfig`]); a link livemix made for
/// one is its own and is not reported here; and a *foreign link* is a real
/// PipeWire link on the same pairing that somebody else asked for — a patchbay,
/// `pw-link`, a session manager putting a device back. It is reported so the
/// patchbay can draw it, since a tick that only showed livemix's own links would
/// say a port was unwired while audio was running through it.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct ForeignLink {
    /// The link's own global id, which is what taking it down names.
    pub id: GlobalId,
    /// The livemix port this end of it lands on, and which channel of it.
    pub port: PortId,
    pub channel: u32,
    /// The graph port at the other end, by the id the patchbay's rows are keyed
    /// on.
    pub peer: GlobalId,
}

/// Every foreign link livemix can currently see, as one set.
///
/// Sent whole rather than diffed, because what is worth knowing is the shape of
/// the set — a cell asks "is this pairing wired by somebody else", which is a
/// question about all of them — and because the daemon reports a link going
/// away and a link arriving as two events with nothing joining them.
#[derive(Debug, Encode, Decode)]
pub struct ForeignLinksEvent {
    /// Every foreign link, in a stable order.
    pub links: Vec<ForeignLink>,
}

/// One device another machine is sharing, as this one currently sees it.
///
/// **Live, not stored.** It is what the far end said while the link was up, and
/// it goes when the link does — what survives is the [`Subscription`] over here
/// and the flag over there. A subscribed device that is not currently shared is
/// the same greyed row a named-but-absent local device is, for the same reason,
/// and it is drawn from the subscription rather than from this.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct SharedDevice {
    /// Which machine is sharing it, and that machine's own name for it. The
    /// pair, because a device's number is the sharing machine's own and two
    /// machines number theirs separately.
    pub machine: MachineId,
    pub device: MidiDeviceId,
    /// What that machine calls it, which is what this one draws.
    pub name: String,
    /// Whether it has anything to be told, and so whether driving it is
    /// something to offer at all.
    pub feedback: bool,
    /// Which machine currently drives it, if any — possibly this one.
    ///
    /// Said by the sharing end so that every subscriber draws the same answer
    /// rather than each believing it won the claim.
    pub driven_by: Option<MachineId>,
}

/// Every device every joined machine is currently sharing, as one set.
///
/// Sent whole rather than diffed, for the reason [`ForeignLinksEvent`] is: what
/// is worth knowing is the shape of the set, and it is restated whole on the
/// wire it arrived on anyway.
#[derive(Debug, Encode, Decode)]
pub struct SharedDevicesEvent {
    pub devices: Vec<SharedDevice>,
}

/// An object has left the PipeWire graph.
///
/// One shape for nodes and for ports, since the variant that carries it says
/// which of the two left and there is nothing else to say about a thing that is
/// no longer there.
#[derive(Debug, Encode, Decode)]
pub struct GraphObjectRemovedEvent {
    /// The id the object had.
    pub id: GlobalId,
}

/// Message sent when initialy connecting to the server, sending over the state
/// to the client.
/// `#[musli(global)]` because several of the events it carries hold a
/// [`Value`], and an allocator pinned in a variant is pinned in the enum
/// that holds it.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub enum StateEvent {
    /// The client is connected.
    Connected,
    /// A client is fully configured.
    Started,
    /// A streamed port state update.
    PortUpdated(PortUpdatedEvent),
    /// One of a port's configuration values changed. Always follows the
    /// `PortUpdated` that introduced the port, so a value never arrives for a
    /// port the receiver has not been told about.
    #[musli(Text, name = "port-config-updated")]
    PortConfigUpdated(PortConfigUpdatedEvent),
    /// A port has been removed.
    PortRemoved(PortRemovedEvent),
    /// A bus has been updated.
    BusUpdated(BusUpdatedEvent),
    /// One of a bus's configuration values changed. Always follows the
    /// `BusUpdated` that introduced the bus.
    #[musli(Text, name = "bus-config-updated")]
    BusConfigUpdated(BusConfigUpdatedEvent),
    /// A bus has been removed.
    BusRemoved(BusRemovedEvent),
    /// A source feeding a bus has been updated.
    BusInputUpdated(BusInputUpdatedEvent),
    /// A destination the bus mix is delivered to has been updated.
    BusOutputUpdated(BusOutputUpdatedEvent),
    /// A direct out — an input delivered straight to an output, with no bus in
    /// between — has been updated.
    #[musli(Text, name = "port-output-updated")]
    PortOutputUpdated(PortOutputUpdatedEvent),
    /// A DCA has been added or changed.
    #[musli(Text, name = "dca-updated")]
    DcaUpdated(DcaUpdatedEvent),
    /// One of a DCA's configuration values changed. Always follows the
    /// `DcaUpdated` that introduced the DCA.
    #[musli(Text, name = "dca-config-updated")]
    DcaConfigUpdated(DcaConfigUpdatedEvent),
    /// A DCA has been removed.
    #[musli(Text, name = "dca-removed")]
    DcaRemoved(DcaRemovedEvent),
    /// A strip has been put under a DCA, or taken back out.
    #[musli(Text, name = "dca-assigned")]
    DcaAssigned(DcaAssignedEvent),
    /// Update ports order.
    PortsOrdered(PortsOrderedEvent),
    /// Update buses order.
    BusesOrdered(BusesOrderedEvent),
    /// Update DCAs order.
    #[musli(Text, name = "dcas-ordered")]
    DcasOrdered(DcasOrderedEvent),
    /// Received DSP timings.
    TimingsUpdated(TimingsEvent),
    /// Every window the server is still keeping, handed over whole. Sent when a
    /// client connects; after that each `TimingsWindows` is what to append.
    #[musli(Text, name = "timings-history")]
    TimingsHistory(TimingsHistoryEvent),
    /// The windows published since the last of these, to be appended to the
    /// history above.
    #[musli(Text, name = "timings-windows")]
    TimingsWindows(TimingsWindowsEvent),
    /// What each device livemix has open is doing, on a backend that opens its
    /// own. Sent only when it changes, which on a desk that is not glitching is
    /// never.
    #[musli(Text, name = "devices-health")]
    DevicesHealthUpdated(DevicesHealthEvent),
    /// A graph link has been added or updated.
    GraphLinkUpdated(GraphLinkUpdatedEvent),
    /// A graph link has been removed.
    GraphLinkRemoved(GraphLinkRemovedEvent),
    /// A node appeared in the PipeWire graph, or the properties it announced
    /// have changed. Always precedes the ports that belong to it.
    #[musli(Text, name = "graph-node-updated")]
    GraphNodeUpdated(GraphNode),
    /// A node left the PipeWire graph, after every port of it has.
    #[musli(Text, name = "graph-node-removed")]
    GraphNodeRemoved(GraphObjectRemovedEvent),
    /// A port appeared in the PipeWire graph, or the properties it announced
    /// have changed. Never arrives before the node that owns it.
    #[musli(Text, name = "graph-port-updated")]
    GraphPortUpdated(GraphPort),
    /// A port left the PipeWire graph.
    #[musli(Text, name = "graph-port-removed")]
    GraphPortRemoved(GraphObjectRemovedEvent),
    /// The set of links somebody else made onto livemix's ports has changed.
    #[musli(Text, name = "foreign-links-updated")]
    ForeignLinksUpdated(ForeignLinksEvent),
    /// What every joined machine is currently sharing, restated whole.
    SharedDevicesUpdated(SharedDevicesEvent),
    /// A plugin has been added or changed.
    PluginUpdated(PluginUpdatedEvent),
    /// A plugin has been removed.
    PluginRemoved(PluginRemovedEvent),
    /// An application-level configuration value was loaded or changed.
    ConfigUpdated(ConfigUpdatedEvent),
    /// An application-level configuration value is gone.
    #[musli(Text, name = "config-removed")]
    ConfigRemoved(ConfigRemovedEvent),
    /// A session exists, or has been created.
    #[musli(Text, name = "session-updated")]
    SessionUpdated(SessionUpdatedEvent),
    /// One of a session's configuration values changed. Always follows the
    /// `SessionUpdated` that introduced the session.
    #[musli(Text, name = "session-config-updated")]
    SessionConfigUpdated(SessionConfigUpdatedEvent),
    /// A session has been removed.
    #[musli(Text, name = "session-removed")]
    SessionRemoved(SessionRemovedEvent),
    /// The receiving client has joined a session.
    #[musli(Text, name = "session-joined")]
    SessionJoined(SessionJoinedEvent),
    /// Everything the joined session holds has now been stated.
    ///
    /// The other half of [`StateEvent::SessionJoined`], and the reason both
    /// exist: what a session is showing is one row per window and one per
    /// setting, and a client that redrew on each of them would draw the
    /// arrangement being assembled a window at a time. Between the two it
    /// applies without waking anything, and this is what puts the surface up.
    ///
    /// It closes a *join*, where [`StateEvent::Started`] closes a connect: the
    /// machine's own state is stated up front, but the session's cannot be until
    /// the client has said which session it is in, so a surface is only ready
    /// once both have arrived.
    #[musli(Text, name = "session-stated")]
    SessionStated,
    /// How many clients each session is holding.
    #[musli(Text, name = "sessions-presence")]
    SessionsPresence(SessionsPresenceEvent),
    /// What livemix is waiting to learn a MIDI mapping onto, if anything.
    #[musli(Text, name = "midi-learn")]
    MidiLearn(MidiLearnEvent),
    /// Where every link to another livemix stands.
    #[musli(Text, name = "peers")]
    Peers(PeersEvent),
    /// What the graph clock is doing, and what the daemon will let it do.
    #[musli(Text, name = "graph-clock-updated")]
    GraphClockUpdated(GraphClockEvent),
    /// Whether livemix starts with the desktop session.
    #[musli(Text, name = "autostart-updated")]
    AutostartUpdated(AutostartEvent),
    /// Where this server is listening, and where else it could.
    #[musli(Text, name = "server-updated")]
    ServerUpdated(ServerEvent),
    /// A recording track has been added or changed.
    #[musli(Text, name = "track-updated")]
    TrackUpdated(TrackUpdatedEvent),
    /// One of a track's configuration values changed. Always follows the
    /// `TrackUpdated` that introduced the track.
    #[musli(Text, name = "track-config-updated")]
    TrackConfigUpdated(TrackConfigUpdatedEvent),
    /// A track has been removed, and every take on it with it.
    #[musli(Text, name = "track-removed")]
    TrackRemoved(TrackRemovedEvent),
    /// Update tracks order.
    #[musli(Text, name = "tracks-ordered")]
    TracksOrdered(TracksOrderedEvent),
    /// A take has been recorded, moved or cut. Never arrives before the
    /// `TrackUpdated` for the track it sits on.
    #[musli(Text, name = "snippet-updated")]
    SnippetUpdated(SnippetUpdatedEvent),
    /// A take is gone.
    #[musli(Text, name = "snippet-removed")]
    SnippetRemoved(SnippetRemovedEvent),
    RecordingUpdated(RecordingUpdatedEvent),
    RecordingRemoved(RecordingRemovedEvent),
    /// What the playhead is doing.
    ///
    /// Only what it is *doing*: where it has got to rides the meter frame
    /// instead, at sixty a second, because a playhead is something drawn against
    /// rather than state to be agreed on. See [`SamplesBody::transport`].
    #[musli(Text, name = "transport-updated")]
    TransportUpdated(TransportEvent),
}

impl StateEvent {
    pub fn kind(&self) -> &'static str {
        match self {
            StateEvent::Connected => "connected",
            StateEvent::Started => "started",
            StateEvent::PortUpdated(_) => "port-updated",
            StateEvent::PortConfigUpdated(_) => "port-config-updated",
            StateEvent::PortRemoved(_) => "port-removed",
            StateEvent::BusUpdated(_) => "bus-updated",
            StateEvent::BusConfigUpdated(_) => "bus-config-updated",
            StateEvent::BusRemoved(_) => "bus-removed",
            StateEvent::BusInputUpdated(_) => "bus-input-updated",
            StateEvent::BusOutputUpdated(_) => "bus-output-updated",
            StateEvent::PortOutputUpdated(_) => "port-output-updated",
            StateEvent::DcaUpdated(_) => "dca-updated",
            StateEvent::DcaConfigUpdated(_) => "dca-config-updated",
            StateEvent::DcaRemoved(_) => "dca-removed",
            StateEvent::DcaAssigned(_) => "dca-assigned",
            StateEvent::PortsOrdered(_) => "ports-ordered",
            StateEvent::BusesOrdered(_) => "buses-ordered",
            StateEvent::DcasOrdered(_) => "dcas-ordered",
            StateEvent::TimingsUpdated(_) => "timings-updated",
            StateEvent::TimingsHistory(_) => "timings-history",
            StateEvent::TimingsWindows(_) => "timings-windows",
            StateEvent::DevicesHealthUpdated(_) => "devices-health",
            StateEvent::GraphLinkUpdated(_) => "graph-link-updated",
            StateEvent::GraphLinkRemoved(_) => "graph-link-removed",
            StateEvent::GraphNodeUpdated(_) => "graph-node-updated",
            StateEvent::GraphNodeRemoved(_) => "graph-node-removed",
            StateEvent::GraphPortUpdated(_) => "graph-port-updated",
            StateEvent::GraphPortRemoved(_) => "graph-port-removed",
            StateEvent::ForeignLinksUpdated(_) => "foreign-links-updated",
            StateEvent::SharedDevicesUpdated(_) => "shared-devices-updated",
            StateEvent::PluginUpdated(_) => "plugin-updated",
            StateEvent::PluginRemoved(_) => "plugin-removed",
            StateEvent::ConfigUpdated(_) => "config-updated",
            StateEvent::ConfigRemoved(_) => "config-removed",
            StateEvent::SessionUpdated(_) => "session-updated",
            StateEvent::SessionConfigUpdated(_) => "session-config-updated",
            StateEvent::SessionRemoved(_) => "session-removed",
            StateEvent::SessionJoined(_) => "session-joined",
            StateEvent::SessionStated => "session-stated",
            StateEvent::SessionsPresence(_) => "sessions-presence",
            StateEvent::MidiLearn(_) => "midi-learn",
            StateEvent::Peers(_) => "peers",
            StateEvent::GraphClockUpdated(_) => "graph-clock-updated",
            StateEvent::AutostartUpdated(_) => "autostart-updated",
            StateEvent::ServerUpdated(_) => "server-updated",
            StateEvent::TrackUpdated(_) => "track-updated",
            StateEvent::TrackConfigUpdated(_) => "track-config-updated",
            StateEvent::TrackRemoved(_) => "track-removed",
            StateEvent::TracksOrdered(_) => "tracks-ordered",
            StateEvent::SnippetUpdated(_) => "snippet-updated",
            StateEvent::SnippetRemoved(_) => "snippet-removed",
            StateEvent::RecordingUpdated(_) => "recording-updated",
            StateEvent::RecordingRemoved(_) => "recording-removed",
            StateEvent::TransportUpdated(_) => "transport-updated",
        }
    }
}

/// A recording track, as the server now holds it.
#[derive(Debug, Encode, Decode)]
pub struct TrackUpdatedEvent {
    /// The track being updated.
    pub track_id: TrackId,
    /// The order of the track among the lanes.
    pub order: u32,
    /// The strip it taps, and plays back into, or `None` for a lane with no
    /// tap at all.
    ///
    /// **A lane outlives the strip it was recording.** A port unplugged or a
    /// bus removed would otherwise take its takes with it, and those are the
    /// one thing here that cannot be made again — so the lane is detached and
    /// kept, ready to be pointed at something else. It records nothing and
    /// plays nothing while it is in that state, which is the honest answer to
    /// having nowhere to read from and nowhere to play into.
    pub target: Option<TrackTarget>,
    /// Where on that strip.
    pub insertion: Insertion,
    /// Which of the strip's channels reach which of the track's.
    pub channels: ChannelMap,
    /// Where its playback is summed in, or `None` for its own tap; see
    /// [`TrackFeed`].
    pub feed: Option<TrackFeed>,
    /// What it does with a take that does not fit where it feeds.
    pub fold: Fold,
    /// Whether this track is armed.
    pub armed: bool,
    /// A trim on playback; see [`SetTrackStateRequest::gain`].
    pub gain: f32,
    /// Whether this lane's playback is silenced.
    pub muted: bool,
    /// Whether this lane is soloed among the lanes; see
    /// [`SetTrackStateRequest::soloed`].
    pub soloed: bool,
}

impl TrackUpdatedEvent {
    /// Where this lane's playback is summed in: its feed, or its tap.
    ///
    /// **One question with one answer, asked in one place.** Both ends of the
    /// wire resolve it through this rather than each spelling out the fallback,
    /// because a client that read the tap where the server read the feed would
    /// be drawing a lane pointed somewhere it is not heard.
    #[inline]
    pub fn feeds(&self) -> Option<(TrackTarget, Insertion)> {
        match self.feed {
            Some(feed) => Some((feed.target, feed.insertion)),
            None => Some((self.target?, self.insertion)),
        }
    }
}

/// One of a track's configuration values.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct TrackConfigUpdatedEvent {
    /// The track the value belongs to.
    pub track_id: TrackId,
    /// Which setting it is.
    pub key: ConfigKey,
    /// What is stored against it.
    pub value: Value,
}

/// A track is gone.
#[derive(Debug, Encode, Decode)]
pub struct TrackRemovedEvent {
    /// The track that was removed.
    pub track_id: TrackId,
}

/// The order of the tracks, as [`PortsOrderedEvent`] states a port's.
#[derive(Debug, Encode, Decode)]
pub struct TracksOrderedEvent {
    /// Every track and where its lane sits.
    pub orders: Vec<(TrackId, u32)>,
}

/// One take, as the server now holds it.
///
/// Carries the whole snippet rather than whichever field moved, for the reason
/// [`PluginUpdatedEvent`] does: there are only a handful of fields, a cut
/// produces one of these for each half, and a receiver applying a delta would
/// have to know which of the two halves it already had.
#[derive(Debug, Encode, Decode)]
pub struct SnippetUpdatedEvent {
    /// The snippet being updated.
    pub snippet_id: SnippetId,
    /// The track whose lane it sits in.
    pub track_id: TrackId,
    /// The recording it plays a stretch of.
    ///
    /// Several takes may name one: a cut leaves two and a copy makes a third.
    /// What that recording *is* — its rate, its width, how long it is — arrives
    /// as its own event, so a take carries the reference and not a copy.
    pub recording_id: RecordingId,
    /// Where it begins on the transport, in frames.
    pub at: u64,
    /// Where in the recording it starts, in frames. Non-zero on the second half
    /// of a cut, and on a take whose left edge has been pulled in.
    pub offset: u64,
    /// How much of the recording it plays, in frames.
    pub len: u64,
    /// Where it sits in its lane's stack. Highest is on top, and on top is what
    /// plays; see `ReorderSnippetRequest`.
    pub ord: u32,
    /// Whether the take is still being written.
    ///
    /// A snippet is announced the moment recording starts, so the lane draws the
    /// take as it grows rather than appearing when it ends. While this is set,
    /// `len` is what has been written so far and there is more coming.
    pub recording: bool,
    /// Whether this take is silenced.
    ///
    /// **A muted take is not read from the disk at all**, unlike a muted lane,
    /// which is a fader pulled to nothing. A take is either part of what the
    /// lane plays or it is not, which is the same question `recording` answers
    /// and is answered in the same place; see `tracks::store`. It is why muting
    /// one counts as an edit to the arrangement.
    pub muted: bool,
}

/// One recording: a file on the disk, and what it holds.
///
/// Its own event rather than fields on every take that names it, which is the
/// whole point of the two being separate rows: a cut and a copy add takes and
/// change nothing about the audio, and two takes cannot come to disagree about
/// how long a recording is.
#[derive(Debug, Encode, Decode)]
pub struct RecordingUpdatedEvent {
    pub recording_id: RecordingId,
    /// The name within the tracks directory, never a path.
    pub file: String,
    /// What the file holds. A recording whose rate is not the graph's is drawn
    /// but not played; see the `recordings` table.
    pub rate: u32,
    pub channels: u8,
    /// What its samples are. [`SampleFormat::Float32`] for everything livemix
    /// recorded itself, and whatever an imported file turned out to be.
    pub format: SampleFormat,
    /// How long it is, in frames.
    ///
    /// **What bounds a resize**: a take may be pulled out to the whole of its
    /// recording and no further. While a take is being written this grows with
    /// it, which is what lets the take being recorded grow too.
    pub frames: u64,
}

/// A recording is gone, and so is its file.
#[derive(Debug, Encode, Decode)]
pub struct RecordingRemovedEvent {
    pub recording_id: RecordingId,
}

/// A take is gone.
#[derive(Debug, Encode, Decode)]
pub struct SnippetRemovedEvent {
    /// The snippet that was removed.
    pub snippet_id: SnippetId,
    /// The track it was on, so a receiver can find its lane without having kept
    /// an index from snippets back to tracks.
    pub track_id: TrackId,
}

/// What the playhead is doing.
#[derive(Debug, Encode, Decode)]
pub struct TransportEvent {
    /// The transport, whole.
    pub transport: TransportState,
    /// Where recordings are being written, as the server resolved it.
    ///
    /// Reported rather than derived, for the reason `ServerEvent::bound` is: the
    /// setting may be absent, in which case the answer depends on the platform
    /// and the environment the server was started in, and a browser cannot know
    /// either. It is what the settings page shows beneath the directory it can
    /// set, and what an error about a full disk has to be able to name.
    pub directory: String,
}

/// Output samples send.
#[derive(Debug, Encode, Decode)]
pub struct SamplesBody {
    /// Samples collected, one entry per target with a level per channel.
    pub samples: Vec<(SampleTarget, MeterLevels)>,
    /// Live levels for every dynamics plugin that is processing, one entry per
    /// instance. Rides along with the meters because it is the same kind of
    /// data at the same rate, something a curve is drawn against, not state.
    pub plugins: Vec<(PluginId, PluginLevels)>,
    /// Where the playhead is, in frames, and whether it is moving.
    ///
    /// Here for the same reason the plugin levels are: it is read sixty times a
    /// second and drawn against, not agreed on. Broadcasting a position as state
    /// would be sixty state events a second, each of which every browser would
    /// have to decide whether to drop as its own.
    ///
    /// The flags ride along with it rather than only on
    /// [`StateEvent::TransportUpdated`], because a playhead that stopped moving
    /// and a transport that stopped are the same thing seen twice, and drawing
    /// them from two clocks makes the button and the ruler disagree for a tick.
    pub transport: TransportState,
}

/// A frame of frequency-domain (spectrum) magnitudes for the targets that have
/// analysis enabled.
///
/// Each entry pairs a target with magnitudes measured directly in the
/// logarithmic frequency ranges described by `bands`.
#[derive(Debug, Encode, Decode)]
pub struct SpectraBody {
    /// The graph's negotiated sample rate in Hz, or `0` if not yet known.
    pub sample_rate: u32,
    /// Shared frequency ranges for every channel block in `spectra`.
    pub bands: Vec<SpectrumBand>,
    /// The spectra collected this frame, one entry per analyzed target.
    pub spectra: Vec<Spectrum>,
}

pub const DEFAULT_SPECTRUM_BANDS: usize = 60;
pub const MAX_SPECTRUM_BANDS: usize = 160;
pub const MIN_SPECTRUM_BANDS: usize = 16;
pub const MIN_LOG_FREQUENCY: f32 = 20.0;

/// One native analyzer band's frequency range.
#[derive(Debug, Clone, Copy, PartialEq, Encode, Decode)]
pub struct SpectrumBand {
    pub lower_hz: f32,
    pub upper_hz: f32,
}

/// Construct one of the analyzer's equal-width display bands.
///
/// The first band covers DC through 20 Hz. The rest are constant-ratio bands
/// through Nyquist, so a view can reserve one slot for the zero-frequency
/// origin and use a logarithmic axis everywhere above it.
pub fn spectrum_band(index: usize, bands: usize, sample_rate: u32) -> SpectrumBand {
    let bands = bands.clamp(MIN_SPECTRUM_BANDS, MAX_SPECTRUM_BANDS);
    let index = index.min(bands - 1);
    let nyquist = sample_rate as f32 * 0.5;

    if nyquist <= MIN_LOG_FREQUENCY {
        let width = nyquist / bands as f32;
        return SpectrumBand {
            lower_hz: index as f32 * width,
            upper_hz: (index + 1) as f32 * width,
        };
    }

    if index == 0 {
        return SpectrumBand {
            lower_hz: 0.0,
            upper_hz: MIN_LOG_FREQUENCY,
        };
    }

    let logarithmic = bands - 1;
    let ratio = nyquist / MIN_LOG_FREQUENCY;
    let at = |edge: usize| MIN_LOG_FREQUENCY * ratio.powf(edge as f32 / logarithmic as f32);

    SpectrumBand {
        lower_hz: at(index - 1),
        upper_hz: at(index),
    }
}

/// One analyzed target's magnitudes for a single frame.
///
/// A stereo target is analyzed a channel at a time, so `bins` holds each
/// channel's magnitudes one after another and `channels` says how many. The
/// count travels with the data rather than being inferred from the target's
/// layout, so a frame is always split the way it was actually produced, even
/// across the moment a port's layout changes.
#[derive(Debug, Encode, Decode)]
pub struct Spectrum {
    /// The target the magnitudes belong to.
    pub target: SampleTarget,
    /// Where on that target's strip the analyzer tapped.
    ///
    /// A target can be analysed at more than one point at once (a strip's own
    /// analyzer where its meter reads, and a plugin's where that plugin sits),
    /// so a frame may carry several entries for one target and this is what
    /// tells them apart.
    pub insertion: Insertion,
    /// How many channels' worth of magnitudes `magnitudes` holds.
    pub channels: u32,
    /// Per-band magnitudes, `channels` blocks of equal length.
    pub magnitudes: Vec<f32>,
}

#[cfg(test)]
mod tests {
    use core::str::FromStr;

    use super::{
        AddGraphLinkRequest, BusId, Channel, ChannelMap, Color, ConfigField,
        DEFAULT_SPECTRUM_BANDS, DcaId, Direction, GraphLinkId, GraphLinkUpdatedEvent, HealthEvent,
        Insertion, MAX_CHANNELS, MixId, PEAK_BUCKET, PEAK_LEVELS, ParseRawIdError, PluginId,
        PortId, RawId, Rule, SessionId, SessionItem, Signal, StateEvent, SurfaceId, ValueExt,
        WindowId, peak_bucket, peak_level, spectrum_band, value_from_json,
    };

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
