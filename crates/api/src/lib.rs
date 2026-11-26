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
    mix_of, strip_template_key, strip_template_of, surface_key, surface_of, window_key, window_of,
};

mod config_key;
pub use self::config_key::{
    ConfigKey, ConfigKeyErrorKind, ConfigSegment, MAX_SEGMENTS, ParseConfigKeyError,
};

pub mod schema;
mod stored;
pub use self::stored::is_default;

mod graph_config;
pub use self::graph_config::GraphConfig;

mod latency_config;
pub use self::latency_config::{LatencyConfig, LatencySwitch};
mod device_periods;
pub use self::device_periods::DevicePeriods;

mod server_config;
pub use self::server_config::{Bind, ParseBindError, ServerConfig};

mod addressable;
pub use self::addressable::{
    Entity, EntityKind, ListEntitiesRequest, ListEntitiesResponse, Param, ParamChange, ParamKind,
    ParamResponse, ReadParamRequest, WriteParamRequest,
};

mod solo_config;
pub use self::solo_config::SoloConfig;

mod tracks_config;
pub use self::tracks_config::{NoteValue, TakeFormat, Tempo, TracksConfig, ZoomFocus};

mod tutorial_config;
pub use self::tutorial_config::{ParseVersionError, TutorialConfig, Version};

mod current_project_config;
pub use self::current_project_config::CurrentProjectConfig;

mod transport;
pub use self::transport::{TransportCommand, TransportState};

pub use koine::country::{Country, ParseCountryErr};
pub use koine::language::{Language, ParseLanguageErr};

mod flags;

mod locale;
pub use self::locale::Locale;

mod recording_stem;
pub use self::recording_stem::written_stem;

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
pub use self::graph::{
    GlobalId, GraphNode, GraphPort, Periods, Props, REMOTE_BIT, Role, SYNTHETIC_BIT,
    VIRTUAL_INSTRUMENT_NAME, VIRTUAL_INSTRUMENT_NODE, VIRTUAL_INSTRUMENT_PORT, is_synthetic,
};

pub mod fader;

pub mod crossing;
pub use self::crossing::Endpoints;

mod graph_link;
pub use self::graph_link::{GraphLinkConfig, Layout, LinkTarget};

mod control;
pub use self::control::{
    ControlAddress, ControlStrip, GlobalControl, ParseControlError, PluginControl, RouteAddress,
    RouteFacts, RouteVoid, StripControl, TrackControl,
};

pub use midi::display as mcu_display;
pub use midi::mcu::{self, McuControl, McuGroup, McuKind};
pub use midi::{Grip, MidiMode, MidiRange, Takeover, binding as midi_binding};

mod controller;
pub use self::controller::{Controller, MidiProtocol};

mod layouts;
pub use self::layouts::{
    LAYOUT_VERSION, MIX_VERSION, SURFACE_COLUMNS, SURFACE_ROWS, SURFACE_VERSION, StoredCell,
    StoredLayout, StoredMix, StoredRow, StoredSurface, StoredTemplate,
};

mod desk_file;
pub use self::desk_file::{
    DESK_FILE_FORMAT, DESK_FILE_VERSION, DeskBus, DeskBusOutput, DeskBuses, DeskChain,
    DeskController, DeskControllers, DeskDca, DeskDirectOut, DeskFile, DeskFileError,
    DeskImportMode, DeskLayouts, DeskLink, DeskMapping, DeskMixers, DeskPlugin, DeskPort,
    DeskSection, DeskSend, DeskSettings, DeskStrips,
};

mod midi_watch;
pub use self::midi_watch::{MidiWatch, MidiWatchTarget};

mod fade;
pub use self::fade::FadeShape;

pub mod parts;

mod node;
pub use self::node::Node;

mod midi_mapping;
pub use self::midi_mapping::{MidiMapping, Trigger};

pub use midi::{BEND_CENTRE, MidiControl, MidiControlKind, MidiMessage, note_name};

mod subscription;
pub use self::subscription::Subscription;

mod peer_config;
#[cfg(feature = "rand")]
pub use self::peer_config::generate_key;
pub use self::peer_config::{KEY_BYTES, PeerConfig};

mod peer;
pub use self::peer::Peer;

mod systray_config;
pub use self::systray_config::SystrayConfig;

/// The application wire protocol spoken by this build, stated in the
/// websocket handshake as musli-web's application version.
///
/// Increment this when a request or broadcast changes meaning or its wire
/// representation. This is deliberately independent from musli-web's envelope
/// version: that version protects the envelope, while this one protects the
/// livemix API carried inside it.
pub const PROTOCOL_VERSION: u32 = 9;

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

    pub type SetPortOutputGain;
    impl Endpoint for SetPortOutputGain {
        impl Request for SetPortOutputGainRequest;
        type Response<'de> = Empty;
    }

    pub type SetPortOutputDelay;
    impl Endpoint for SetPortOutputDelay {
        impl Request for SetPortOutputDelayRequest;
        type Response<'de> = Empty;
    }

    pub type SetPortReportLatency;
    impl Endpoint for SetPortReportLatency {
        impl Request for SetPortReportLatencyRequest;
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

    pub type SetGraphLinkExclusive;
    impl Endpoint for SetGraphLinkExclusive {
        impl Request for SetGraphLinkExclusiveRequest;
        type Response<'de> = Empty;
    }

    pub type SetGraphLinkLayout;
    impl Endpoint for SetGraphLinkLayout {
        impl Request for SetGraphLinkLayoutRequest;
        type Response<'de> = Empty;
    }

    pub type RemapGraphLink;
    impl Endpoint for RemapGraphLink {
        impl Request for RemapGraphLinkRequest;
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

    pub type SetPluginSetting;
    impl Endpoint for SetPluginSetting {
        impl<'de> Request for SetPluginSettingRequest<'de>;
        type Response<'de> = Empty;
    }

    pub type SetPluginKey;
    impl Endpoint for SetPluginKey {
        impl Request for SetPluginKeyRequest;
        type Response<'de> = Empty;
    }

    pub type SetPluginChainPort;
    impl Endpoint for SetPluginChainPort {
        impl Request for SetPluginChainPortRequest;
        type Response<'de> = Empty;
    }

    pub type SetPluginChainChannels;
    impl Endpoint for SetPluginChainChannels {
        impl Request for SetPluginChainChannelsRequest;
        type Response<'de> = Empty;
    }

    pub type SetPluginWidth;
    impl Endpoint for SetPluginWidth {
        impl Request for SetPluginWidthRequest;
        type Response<'de> = Empty;
    }

    pub type SetPluginName;
    impl Endpoint for SetPluginName {
        impl Request for SetPluginNameRequest;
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

    pub type WatchArriving;
    impl Endpoint for WatchArriving {
        impl Request for WatchArrivingRequest;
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

    pub type RemoveRaw;
    impl Endpoint for RemoveRaw {
        impl Request for RemoveRawRequest;
        type Response<'de> = Empty;
    }

    pub type ExportDesk;
    impl Endpoint for ExportDesk {
        impl Request for ExportDeskRequest;
        type Response<'de> = ExportDeskResponse;
    }

    pub type ImportDesk;
    impl Endpoint for ImportDesk {
        impl Request for ImportDeskRequest;
        type Response<'de> = ImportDeskResponse;
    }

    pub type AddSession;
    impl Endpoint for AddSession {
        impl Request for AddSessionRequest;
        type Response<'de> = AddSessionResponse;
    }

    pub type SetSessionConfig;
    impl Endpoint for SetSessionConfig {
        impl Request for SetSessionConfigRequest;
        type Response<'de> = SetSessionConfigResponse;
    }

    pub type SendToSession;
    impl Endpoint for SendToSession {
        impl Request for SendToSessionRequest;
        type Response<'de> = SendToSessionResponse;
    }

    pub type RemoveSession;
    impl Endpoint for RemoveSession {
        impl Request for RemoveSessionRequest;
        type Response<'de> = RemoveSessionResponse;
    }

    pub type JoinSession;
    impl Endpoint for JoinSession {
        impl Request for JoinSessionRequest;
        type Response<'de> = JoinSessionResponse;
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

    pub type SetVirtualInstrument;
    impl Endpoint for SetVirtualInstrument {
        impl Request for SetVirtualInstrumentRequest;
        type Response<'de> = Empty;
    }

    pub type VirtualNote;
    impl Endpoint for VirtualNote {
        impl Request for VirtualNoteRequest;
        type Response<'de> = Empty;
    }

    pub type AuditionNote;
    impl Endpoint for AuditionNote {
        impl Request for AuditionNoteRequest;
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
        type Response<'de> = SetAutostartResponse;
    }

    pub type Restart;
    impl Endpoint for Restart {
        impl Request for RestartRequest;
        type Response<'de> = RestartResponse;
    }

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
        type Response<'de> = TrackActionResponse;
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

    pub type MoveSnippets;
    impl Endpoint for MoveSnippets {
        impl Request for MoveSnippetsRequest;
        type Response<'de> = Empty;
    }

    pub type CopySnippets;
    impl Endpoint for CopySnippets {
        impl Request for CopySnippetsRequest;
        type Response<'de> = Empty;
    }

    pub type RemoveSnippets;
    impl Endpoint for RemoveSnippets {
        impl Request for RemoveSnippetsRequest;
        type Response<'de> = TrackBatchResponse;
    }

    pub type EditNotesBatch;
    impl Endpoint for EditNotesBatch {
        impl Request for EditNotesBatchRequest;
        type Response<'de> = EditNotesBatchResponse;
    }

    pub type CutSnippet;
    impl Endpoint for CutSnippet {
        impl Request for CutSnippetRequest;
        type Response<'de> = TrackActionResponse;
    }

    pub type JoinSnippets;
    impl Endpoint for JoinSnippets {
        impl Request for JoinSnippetsRequest;
        type Response<'de> = TrackBatchResponse;
    }

    pub type PartSnippet;
    impl Endpoint for PartSnippet {
        impl Request for PartSnippetRequest;
        type Response<'de> = Empty;
    }

    pub type ShapeSnippet;
    impl Endpoint for ShapeSnippet {
        impl Request for ShapeSnippetRequest;
        type Response<'de> = Empty;
    }

    pub type FadeSnippet;
    impl Endpoint for FadeSnippet {
        impl Request for FadeSnippetRequest;
        type Response<'de> = Empty;
    }

    pub type SlidePart;
    impl Endpoint for SlidePart {
        impl Request for SlidePartRequest;
        type Response<'de> = Empty;
    }

    pub type RemoveSnippet;
    impl Endpoint for RemoveSnippet {
        impl Request for RemoveSnippetRequest;
        type Response<'de> = TrackActionResponse;
    }

    pub type SetTransport;
    impl Endpoint for SetTransport {
        impl Request for SetTransportRequest;
        type Response<'de> = Empty;
    }

    pub type LoadTakePlayer;
    impl Endpoint for LoadTakePlayer {
        impl Request for LoadTakePlayerRequest;
        type Response<'de> = TakePlayerResponse;
    }

    pub type TakePlayer;
    impl Endpoint for TakePlayer {
        impl Request for TakePlayerRequest;
        type Response<'de> = TakePlayerResponse;
    }

    pub type ControlTakePlayer;
    impl Endpoint for ControlTakePlayer {
        impl Request for ControlTakePlayerRequest;
        type Response<'de> = TakePlayerResponse;
    }

    pub type MoveTakePlayer;
    impl Endpoint for MoveTakePlayer {
        impl Request for MoveTakePlayerRequest;
        type Response<'de> = TakePlayerResponse;
    }

    pub type SnippetPeaks;
    impl Endpoint for SnippetPeaks {
        impl Request for SnippetPeaksRequest;
        type Response<'de> = SnippetPeaksResponse;
    }

    pub type SnippetNotes;
    impl Endpoint for SnippetNotes {
        impl Request for SnippetNotesRequest;
        type Response<'de> = SnippetNotesResponse;
    }

    pub type EditNotes;
    impl Endpoint for EditNotes {
        impl Request for EditNotesRequest;
        type Response<'de> = EditNotesResponse;
    }

    pub type DrawTake;
    impl Endpoint for DrawTake {
        impl Request for DrawTakeRequest;
        type Response<'de> = DrawTakeResponse;
    }

    pub type PlaceLibraryTake;
    impl Endpoint for PlaceLibraryTake {
        impl Request for PlaceLibraryTakeRequest;
        type Response<'de> = PlaceLibraryTakeResponse;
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

    pub type SetSnippetName;
    impl Endpoint for SetSnippetName {
        impl Request for SetSnippetNameRequest;
        type Response<'de> = Empty;
    }

    pub type Undo;
    impl Endpoint for Undo {
        impl Request for UndoRequest;
        type Response<'de> = UndoResponse;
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

    pub type SetTrackCapture;
    impl Endpoint for SetTrackCapture {
        impl Request for SetTrackCaptureRequest;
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

    pub type CreateLibraryFolder;
    impl Endpoint for CreateLibraryFolder {
        impl Request for CreateLibraryFolderRequest;
        type Response<'de> = LibraryFolderResponse;
    }

    pub type RenameLibraryFolder;
    impl Endpoint for RenameLibraryFolder {
        impl Request for RenameLibraryFolderRequest;
        type Response<'de> = LibraryFolderResponse;
    }

    pub type MoveLibraryFolder;
    impl Endpoint for MoveLibraryFolder {
        impl Request for MoveLibraryFolderRequest;
        type Response<'de> = LibraryFolderResponse;
    }

    pub type RemoveLibraryFolder;
    impl Endpoint for RemoveLibraryFolder {
        impl Request for RemoveLibraryFolderRequest;
        type Response<'de> = LibraryFolderResponse;
    }

    pub type OpenLogs;
    impl Endpoint for OpenLogs {
        impl Request for OpenLogsRequest;
        type Response<'de> = Empty;
    }

    pub type ListFolders;
    impl Endpoint for ListFolders {
        impl Request for ListFoldersRequest;
        type Response<'de> = ListFoldersResponse;
    }

    pub type Logs;
    impl Endpoint for Logs {
        impl Request for LogsRequest;
        type Response<'de> = LogsResponse;
    }

    pub type ClientError;
    impl Endpoint for ClientError {
        impl Request for ClientErrorRequest;
        type Response<'de> = ClientErrorResponse;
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

    pub type RetiredTakes;
    impl Endpoint for RetiredTakes {
        impl Request for RetiredTakesRequest;
        type Response<'de> = RetiredTakesResponse;
    }

    pub type RestoreRetiredTake;
    impl Endpoint for RestoreRetiredTake {
        impl Request for RestoreRetiredTakeRequest;
        type Response<'de> = RetiredTakeResponse;
    }

    pub type RemoveRetiredTake;
    impl Endpoint for RemoveRetiredTake {
        impl Request for RemoveRetiredTakeRequest;
        type Response<'de> = RetiredTakeResponse;
    }

    pub type RemoveRetiredTakes;
    impl Endpoint for RemoveRetiredTakes {
        impl Request for RemoveRetiredTakesRequest;
        type Response<'de> = RetiredTakeResponse;
    }

    pub type RevealTake;
    impl Endpoint for RevealTake {
        impl Request for RevealTakeRequest;
        type Response<'de> = RevealResponse;
    }

    pub type RevealRetiredTakes;
    impl Endpoint for RevealRetiredTakes {
        impl Request for RevealRetiredTakesRequest;
        type Response<'de> = RevealResponse;
    }

    pub type RebuildPeaks;
    impl Endpoint for RebuildPeaks {
        impl Request for RebuildPeaksRequest;
        type Response<'de> = RebuildPeaksResponse;
    }

    pub type CheckRecording;
    impl Endpoint for CheckRecording {
        impl Request for CheckRecordingRequest;
        type Response<'de> = CheckRecordingResponse;
    }

    pub type RepairRecording;
    impl Endpoint for RepairRecording {
        impl Request for RepairRecordingRequest;
        type Response<'de> = RepairRecordingResponse;
    }

    pub type SetRecordingConfig;
    impl Endpoint for SetRecordingConfig {
        impl Request for SetRecordingConfigRequest;
        type Response<'de> = SetRecordingConfigResponse;
    }

    pub type LibraryRecordings;
    impl Endpoint for LibraryRecordings {
        impl Request for LibraryRecordingsRequest;
        type Response<'de> = LibraryRecordingsResponse;
    }

    pub type ProjectRecordings;
    impl Endpoint for ProjectRecordings {
        impl Request for ProjectRecordingsRequest;
        type Response<'de> = LibraryRecordingsResponse;
    }

    pub type ImportFromProject;
    impl Endpoint for ImportFromProject {
        impl Request for ImportFromProjectRequest;
        type Response<'de> = ImportFromProjectResponse;
    }

    pub type RecordingHistory;
    impl Endpoint for RecordingHistory {
        impl Request for RecordingHistoryRequest;
        type Response<'de> = RecordingHistoryResponse;
    }

    pub type RemoveRecording;
    impl Endpoint for RemoveRecording {
        impl Request for RemoveRecordingRequest;
        type Response<'de> = RemoveRecordingResponse;
    }

    pub type ConvertRecording;
    impl Endpoint for ConvertRecording {
        impl Request for ConvertRecordingRequest;
        type Response<'de> = ConvertRecordingResponse;
    }

    pub type DeleteRecording;
    impl Endpoint for DeleteRecording {
        impl Request for DeleteRecordingRequest;
        type Response<'de> = RetiredTakeResponse;
    }

    pub type RelinkRecording;
    impl Endpoint for RelinkRecording {
        impl Request for RelinkRecordingRequest;
        type Response<'de> = RelinkRecordingResponse;
    }

    pub type Projects;
    impl Endpoint for Projects {
        impl Request for ProjectsRequest;
        type Response<'de> = ProjectsResponse;
    }

    pub type SaveProject;
    impl Endpoint for SaveProject {
        impl Request for SaveProjectRequest;
        type Response<'de> = SaveProjectResponse;
    }

    pub type SaveCurrentProject;
    impl Endpoint for SaveCurrentProject {
        impl Request for SaveCurrentProjectRequest;
        type Response<'de> = SaveProjectResponse;
    }

    pub type CurrentProject;
    impl Endpoint for CurrentProject {
        impl Request for CurrentProjectRequest;
        type Response<'de> = CurrentProjectResponse;
    }

    pub type OpenProject;
    impl Endpoint for OpenProject {
        impl Request for OpenProjectRequest;
        type Response<'de> = ProjectResponse;
    }

    pub type RenameProject;
    impl Endpoint for RenameProject {
        impl Request for RenameProjectRequest;
        type Response<'de> = ProjectResponse;
    }

    pub type RemoveProject;
    impl Endpoint for RemoveProject {
        impl Request for RemoveProjectRequest;
        type Response<'de> = ProjectResponse;
    }

    pub type FileProject;
    impl Endpoint for FileProject {
        impl Request for FileProjectRequest;
        type Response<'de> = ProjectResponse;
    }

    pub type NewProject;
    impl Endpoint for NewProject {
        impl Request for NewProjectRequest;
        type Response<'de> = ProjectResponse;
    }

    pub type CreateProjectFolder;
    impl Endpoint for CreateProjectFolder {
        impl Request for CreateProjectFolderRequest;
        type Response<'de> = ProjectFolderResponse;
    }

    pub type RenameProjectFolder;
    impl Endpoint for RenameProjectFolder {
        impl Request for RenameProjectFolderRequest;
        type Response<'de> = ProjectFolderResponse;
    }

    pub type RemoveProjectFolder;
    impl Endpoint for RemoveProjectFolder {
        impl Request for RemoveProjectFolderRequest;
        type Response<'de> = ProjectFolderResponse;
    }

    pub type ExportProject;
    impl Endpoint for ExportProject {
        impl Request for ExportProjectRequest;
        type Response<'de> = ExportProjectResponse;
    }

    pub type ImportProject;
    impl Endpoint for ImportProject {
        impl Request for ImportProjectRequest;
        type Response<'de> = ImportProjectResponse;
    }

    pub type ListEntities;
    impl Endpoint for ListEntities {
        impl Request for ListEntitiesRequest;
        type Response<'de> = ListEntitiesResponse;
    }

    pub type ReadParam;
    impl Endpoint for ReadParam {
        impl Request for ReadParamRequest;
        type Response<'de> = ParamResponse;
    }

    pub type WriteParam;
    impl Endpoint for WriteParam {
        impl Request for WriteParamRequest;
        type Response<'de> = ParamResponse;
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
            #[derive(Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
            #[repr(transparent)]
            $vis struct $name(u64);

            /// **An identifier is the number it is and the text it prints as**,
            /// and which of the two is written is the mode's answer rather than
            /// the caller's: binary carries the number, and anything textual —
            /// the stored JSON, which is what every `*_config` table holds —
            /// carries the URL-safe base64 that identifier is called everywhere
            /// a person reads one.
            impl<M> Encode<M> for $name
            where
                M: 'static,
            {
                type Encode = Self;

                const IS_BITWISE_ENCODE: bool = false;

                #[inline]
                fn encode<E>(&self, encoder: E) -> Result<(), E::Error>
                where
                    E: Encoder<Mode = M>,
                {
                    if TypeId::of::<M>() == TypeId::of::<Text>() {
                        return musli::display::encode(self, encoder);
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
                        return musli::display::decode(decoder);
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
    pub struct RecordingId;
    /// One project: a named, saved copy of the whole tracks state.
    pub struct ProjectId;
    /// One mixer of the workspace: a name, which strips it shows and how many
    /// at a time.
    pub struct MixId;
    /// One control surface of the workspace: a grid of live references to
    /// controls that live somewhere else.
    pub struct SurfaceId;
    /// One strip layout the whole desk can borrow: the rows a strip is built
    /// from and what stands in each of their columns, and nothing about any one
    /// strip.
    pub struct StripTemplateId;
    /// One controller: what it is called, what it looks like, and which of the
    /// desk's ports are joined to it.
    pub struct ControllerId;
    /// One device out in the graph, as *this desk* holds it: what to call it and
    /// what colour to draw it. Minted when somebody first says something about a
    /// device, and matched back to one by the name it publishes.
    pub struct NodeId;
    /// One mapping: a message from a device, and the control it moves.
    pub struct MidiBindingId;
    /// One livemix instance this one is joined to.
    pub struct PeerId;
    /// One livemix *install*, as every machine it has ever been joined to knows
    /// it.
    pub struct MachineId;
    /// One box of the workspace that several windows take turns in.
    pub struct RegionId;
    /// One window of the workspace.
    pub struct WindowId;
}

/// An identifier with the kind stripped off, as a [`ConfigKey`] segment carries
/// one.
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
        let Some(hex) = input.strip_prefix("0x") else {
            return Err(ParseRawIdError::MissingPrefix);
        };

        if hex.is_empty() || hex.bytes().any(|b| b.is_ascii_uppercase()) {
            return Err(ParseRawIdError::InvalidId);
        }

        let id = u64::from_str_radix(hex, 16).map_err(|_| ParseRawIdError::InvalidId)?;
        Ok(Self(id))
    }
}

/// Why a [`RawId`] could not be parsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseRawIdError {
    MissingPrefix,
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
    pub const DEFAULT: Self = Self::EMPTY;

    /// Whether this is the default session, the one session that always exists.
    #[inline]
    pub const fn is_default(self) -> bool {
        self.is_empty()
    }
}

/// Which set of application-level settings a key belongs to.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text)]
pub enum ConfigScope {
    #[musli(Text, name = "global")]
    Global,
    #[musli(Text, name = "session")]
    Session,
}

/// One row of one keyed configuration table: what a raw settings view is aimed
/// at.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[musli(Text, tag = "type")]
pub enum RawTarget {
    #[default]
    #[musli(Text, name = "global")]
    Global,
    #[musli(Text, name = "session")]
    Session,
    #[musli(Text, name = "port")]
    Port { id: PortId },
    #[musli(Text, name = "bus")]
    Bus { id: BusId },
    #[musli(Text, name = "dca")]
    Dca { id: DcaId },
    #[musli(Text, name = "controller")]
    Controller { id: ControllerId },
    #[musli(Text, name = "send")]
    Send { bus: BusId, port: PortId },
    #[musli(Text, name = "bus-output")]
    BusOutput { bus: BusId, port: PortId },
    #[musli(Text, name = "direct-out")]
    DirectOut { from: PortId, to: PortId },
    #[musli(Text, name = "plugin")]
    Plugin { host: ChainHost, id: PluginId },
    #[musli(Text, name = "track")]
    Track { id: TrackId },
    #[musli(Text, name = "snippet")]
    Snippet { id: SnippetId },
    #[musli(Text, name = "recording")]
    Recording { id: RecordingId },
}

impl RawTarget {
    /// Whether this is one of the two application-level scopes, whose rows are
    /// removed by [`RemoveConfigRequest`] rather than [`RemoveRawRequest`].
    #[inline]
    pub fn scope(self) -> Option<ConfigScope> {
        match self {
            Self::Global => Some(ConfigScope::Global),
            Self::Session => Some(ConfigScope::Session),
            _ => None,
        }
    }

    /// What deleting `key` from this target's raw view does, or `None` where
    /// the row says what the thing is (its kind, channel, device, place or
    /// endpoints) and must not be deleted. Both the browser and the desk ask
    /// this, so the button and the request agree.
    pub fn removal(self, key: &ConfigKey) -> Option<RawRemoval> {
        use ConfigField as F;

        if let Self::Global | Self::Session | Self::Controller { .. } = self {
            return Some(RawRemoval::Remove);
        }

        if let Self::Port { .. } = self
            && graph_link_of(key).is_some()
        {
            return Some(RawRemoval::Remove);
        }

        let field = ConfigField::from_key(key);

        if let Self::Plugin { .. } = self {
            return match field.filter(|f| ConfigField::PLUGIN_ROW.contains(f)) {
                None => Some(RawRemoval::Reset),
                Some(F::Name | F::Enabled) => Some(RawRemoval::Reset),
                Some(_) => None,
            };
        }

        let field = field?;

        let optional = match self {
            Self::Port { .. } => matches!(
                field,
                F::Color | F::TextColor | F::StripLayout | F::ReportLatency | F::AppHold
            ),
            Self::Bus { .. } | Self::Dca { .. } | Self::Track { .. } => {
                matches!(field, F::Color | F::TextColor | F::StripLayout)
            }
            _ => false,
        };

        if optional {
            return Some(RawRemoval::Remove);
        }

        let reset = match self {
            Self::Port { .. } => matches!(
                field,
                F::Name
                    | F::Desktop
                    | F::MidiEnabled
                    | F::Width
                    | F::Trim
                    | F::OutputGain
                    | F::Polarity
                    | F::Gain
                    | F::Mute
                    | F::Solo
                    | F::Balance
                    | F::Analyze
                    | F::Meter
                    | F::Monitor
                    | F::OutputDelay
                    | F::AutoOutputDelay
                    | F::Connected
                    | F::Disconnectable
            ),
            Self::Bus { .. } => matches!(
                field,
                F::Name
                    | F::Desktop
                    | F::MidiEnabled
                    | F::Width
                    | F::Gain
                    | F::Mute
                    | F::Solo
                    | F::Balance
                    | F::Analyze
                    | F::Meter
            ),
            Self::Dca { .. } => matches!(
                field,
                F::Name | F::Desktop | F::Width | F::Gain | F::Mute | F::Solo
            ),
            Self::Send { .. } => matches!(
                field,
                F::Gain | F::Mute | F::Solo | F::Balance | F::Analyze | F::Meter
            ),
            Self::Track { .. } => matches!(
                field,
                F::Name | F::Height | F::Fold | F::Capture | F::Armed | F::Gain | F::Mute | F::Solo
            ),
            Self::Snippet { .. } => matches!(field, F::Name | F::Mute),
            _ => false,
        };

        reset.then_some(RawRemoval::Reset)
    }
}

impl RawTarget {
    /// [`RawTarget::removal`] for a port on `direction`'s side of the graph,
    /// which leaves out the settings that only apply on the other side: a
    /// delete there would change nothing. See [`ConfigField::port_side`].
    pub fn port_removal(self, key: &ConfigKey, direction: Direction) -> Option<RawRemoval> {
        let removal = self.removal(key)?;

        let side = ConfigField::from_key(key).and_then(ConfigField::port_side);

        if side.is_some_and(|side| side != direction) {
            return None;
        }

        Some(removal)
    }
}

/// What deleting one row of a raw view does to the thing it belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawRemoval {
    /// The row is taken off disk and the thing has no value for it any more.
    Remove,
    /// The setting always has a value, so it goes back to its default and the
    /// row is written again holding that.
    Reset,
}

/// One thing somebody *made* inside a session: a mixer, a control surface.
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
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type")]
pub enum ControlTarget {
    #[musli(Text, name = "port")]
    Port { id: PortId },
    #[musli(Text, name = "bus-input")]
    BusInput { bus: BusId, port: PortId },
    #[musli(Text, name = "bus")]
    Bus { id: BusId },
    #[musli(Text, name = "dca")]
    Dca { id: DcaId },
}

/// What a DCA is assigned to.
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
    #[inline]
    pub fn chain_host(self) -> ChainHost {
        match self {
            TrackTarget::Port { id } => ChainHost::Port { id },
            TrackTarget::Bus { id } => ChainHost::Bus { id },
        }
    }

    /// A lane can be armed before anything reaches its tap, so this reads the
    /// port's configured capabilities rather than its current activity.
    #[inline]
    pub fn offers(self, capabilities: impl FnOnce(PortId) -> Option<Carries>) -> (bool, bool) {
        match self {
            TrackTarget::Port { id } => match capabilities(id) {
                Some(carries) => (carries.audio, carries.events),
                None => (false, false),
            },
            TrackTarget::Bus { .. } => (true, true),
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

/// **The target of a sample.**
///
/// A strip's chain is *two* of these and not one. It stands on the routing
/// matrix as a single end, but that end carries two signals -- what the strip
/// hands the chain, and what the chain hands on -- and which of them is read is
/// the axis the end stands on: as a source it feeds the effects' inputs, as a
/// destination it collects their outputs. Everything between the two is a
/// plugin's own port, and already has a meter of its own.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type")]
pub enum SampleTarget {
    #[musli(Text, name = "port")]
    Port { id: PortId },
    #[musli(Text, name = "bus-input")]
    BusInput { bus: BusId, port: PortId },
    #[musli(Text, name = "bus")]
    Bus { id: BusId },
    #[musli(Text, name = "plugin")]
    Plugin { host: ChainHost, id: PluginId },
    #[musli(Text, name = "plugin-out")]
    PluginOut {
        host: ChainHost,
        id: PluginId,
        output: u8,
    },
    #[musli(Text, name = "plugin-in")]
    PluginIn {
        host: ChainHost,
        id: PluginId,
        input: u8,
    },
    #[musli(Text, name = "chain-in")]
    ChainIn { host: ChainHost },
    #[musli(Text, name = "chain-out")]
    ChainOut { host: ChainHost },
    /// What arrives at a strip, before anything the strip does to it: trim,
    /// effects, fader or mute. Sent only to a client that asks with
    /// [`WatchArriving`].
    #[musli(Text, name = "arriving")]
    Arriving { host: ChainHost },
    /// One of the taps a port or bus strip meters at. The strip's own
    /// [`SampleTarget::Port`] or [`SampleTarget::Bus`] reads the one of them
    /// nearest the output.
    #[musli(Text, name = "tap")]
    Tap { host: ChainHost, at: Insertion },
}

impl SampleTarget {
    /// The point a spectrum of this target is keyed at.
    #[inline]
    pub fn tap(self, insertion: Insertion) -> Insertion {
        match self {
            SampleTarget::Plugin { .. }
            | SampleTarget::PluginOut { .. }
            | SampleTarget::PluginIn { .. }
            | SampleTarget::ChainIn { .. }
            | SampleTarget::ChainOut { .. }
            | SampleTarget::Arriving { .. } => Insertion::Unknown,
            SampleTarget::Tap { at, .. } => at,
            _ => insertion,
        }
    }
}

/// What a plugin chain is attached to.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type")]
pub enum ChainHost {
    #[musli(Text, name = "port")]
    Port { id: PortId },
    #[musli(Text, name = "bus")]
    Bus { id: BusId },
}

/// Which builtin plugin an instance is.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PluginKind {
    #[musli(Text, name = "builtin:eq")]
    Eq,
    #[musli(Text, name = "builtin:compressor")]
    Compressor,
    #[musli(Text, name = "builtin:expander")]
    Expander,
    #[musli(Text, name = "builtin:reverb")]
    Reverb,
    #[musli(Text, name = "builtin:generator")]
    Generator,
    #[musli(Text, name = "builtin:limiter")]
    Limiter,
    #[musli(Text, name = "builtin:align")]
    Align,
    #[musli(Text, name = "builtin:delay")]
    Delay,
    #[musli(Text, name = "builtin:chorus")]
    Chorus,
    #[musli(Text, name = "builtin:phaser")]
    Phaser,
    #[musli(Text, name = "builtin:saturation")]
    Saturation,
    #[musli(Text, name = "builtin:stereo-width")]
    StereoWidth,
    #[musli(Text, name = "builtin:position")]
    Position,
    #[musli(Text, name = "builtin:transient")]
    Transient,
    #[musli(Text, name = "builtin:de-esser")]
    DeEsser,
    #[musli(Text, name = "builtin:amplifier")]
    Amplifier,
    #[musli(Text, name = "builtin:voice")]
    Voice,
    #[musli(Text, name = "builtin:pitch")]
    Pitch,
    #[musli(Text, name = "builtin:synth")]
    Synth,
}

impl PluginKind {
    /// Every builtin plugin, in the order they are offered.
    pub const ALL: &'static [PluginKind] = &[
        PluginKind::Eq,
        PluginKind::Compressor,
        PluginKind::Expander,
        PluginKind::Reverb,
        PluginKind::Delay,
        PluginKind::Chorus,
        PluginKind::Phaser,
        PluginKind::Saturation,
        PluginKind::StereoWidth,
        PluginKind::Position,
        PluginKind::Transient,
        PluginKind::DeEsser,
        PluginKind::Amplifier,
        PluginKind::Limiter,
        PluginKind::Align,
        PluginKind::Generator,
        PluginKind::Voice,
        PluginKind::Pitch,
        PluginKind::Synth,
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
            PluginKind::Chorus => "builtin:chorus",
            PluginKind::Phaser => "builtin:phaser",
            PluginKind::Saturation => "builtin:saturation",
            PluginKind::StereoWidth => "builtin:stereo-width",
            PluginKind::Position => "builtin:position",
            PluginKind::Transient => "builtin:transient",
            PluginKind::DeEsser => "builtin:de-esser",
            PluginKind::Amplifier => "builtin:amplifier",
            PluginKind::Voice => "builtin:voice",
            PluginKind::Pitch => "builtin:pitch",
            PluginKind::Synth => "builtin:synth",
        }
    }

    /// The message this plugin is named by in front of a person. A key rather
    /// than the name itself: this crate is the wire contract, and the word a
    /// person reads belongs to whatever language the surface is in. Use
    /// [`PluginKind::short`] where an identifier is wanted.
    #[inline]
    pub fn label(self) -> &'static str {
        match self {
            PluginKind::Eq => "fx-kind-eq",
            PluginKind::Compressor => "fx-kind-compressor",
            PluginKind::Expander => "fx-kind-expander",
            PluginKind::Reverb => "fx-kind-reverb",
            PluginKind::Generator => "fx-kind-generator",
            PluginKind::Limiter => "fx-kind-limiter",
            PluginKind::Align => "fx-kind-align",
            PluginKind::Delay => "fx-kind-delay",
            PluginKind::Chorus => "fx-kind-chorus",
            PluginKind::Phaser => "fx-kind-phaser",
            PluginKind::Saturation => "fx-kind-saturation",
            PluginKind::StereoWidth => "fx-kind-stereo-width",
            PluginKind::Position => "fx-kind-position",
            PluginKind::Transient => "fx-kind-transient",
            PluginKind::DeEsser => "fx-kind-de-esser",
            PluginKind::Amplifier => "fx-kind-amplifier",
            PluginKind::Voice => "fx-kind-voice",
            PluginKind::Pitch => "fx-kind-pitch",
            PluginKind::Synth => "fx-kind-synth",
        }
    }

    /// The message holding the few characters a plugin is known by where a
    /// whole name will not fit, such as one slot of a chain drawn down the
    /// width of a mixer strip. A key rather than the characters themselves,
    /// even though EQ and CMP would read the same in any language a desk is
    /// used in: the other nine contract an English word, and ALN cannot stand
    /// for alignment where that word does not begin with those letters. Use
    /// [`PluginKind::short`] where an identifier is wanted.
    #[inline]
    pub fn tag(self) -> &'static str {
        match self {
            PluginKind::Eq => "fx-tag-eq",
            PluginKind::Compressor => "fx-tag-compressor",
            PluginKind::Expander => "fx-tag-expander",
            PluginKind::Reverb => "fx-tag-reverb",
            PluginKind::Generator => "fx-tag-generator",
            PluginKind::Limiter => "fx-tag-limiter",
            PluginKind::Align => "fx-tag-align",
            PluginKind::Delay => "fx-tag-delay",
            PluginKind::Chorus => "fx-tag-chorus",
            PluginKind::Phaser => "fx-tag-phaser",
            PluginKind::Saturation => "fx-tag-saturation",
            PluginKind::StereoWidth => "fx-tag-stereo-width",
            PluginKind::Position => "fx-tag-position",
            PluginKind::Transient => "fx-tag-transient",
            PluginKind::DeEsser => "fx-tag-de-esser",
            PluginKind::Amplifier => "fx-tag-amplifier",
            PluginKind::Voice => "fx-tag-voice",
            PluginKind::Pitch => "fx-tag-pitch",
            PluginKind::Synth => "fx-tag-synth",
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
            "builtin:chorus" => Ok(PluginKind::Chorus),
            "builtin:phaser" => Ok(PluginKind::Phaser),
            "builtin:saturation" => Ok(PluginKind::Saturation),
            "builtin:stereo-width" => Ok(PluginKind::StereoWidth),
            "builtin:position" => Ok(PluginKind::Position),
            "builtin:transient" => Ok(PluginKind::Transient),
            "builtin:de-esser" => Ok(PluginKind::DeEsser),
            "builtin:amplifier" => Ok(PluginKind::Amplifier),
            "builtin:voice" => Ok(PluginKind::Voice),
            "builtin:pitch" => Ok(PluginKind::Pitch),
            "builtin:synth" => Ok(PluginKind::Synth),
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
pub use musli::value::Value;

/// Reading a [`Value`] the ways its own accessors do not, and writing one
/// down. A real or a toggle is read with [`Value::as_f64`] and
/// [`Value::as_bool`], text with [`Value::as_str`].
pub trait ValueExt {
    /// The value as whatever it was written from.
    fn decode<'de, T>(&'de self) -> Option<T>
    where
        T: Decode<'de, Text, musli::alloc::Global>;

    /// The value as an integer, if it can be read as one. Unlike
    /// [`Value::as_i64`] a real truncates, which is how decoding one as an
    /// integer reads it, so a stored `3.0` or `2.7` still loads.
    fn to_i64(&self) -> Option<i64>;

    /// The value as the JSON one row of a `*_config` table holds.
    fn to_json(&self) -> Option<String>;

    /// The same JSON as [`Self::to_json`], laid out to be read: two spaces per
    /// level of nesting, one member to a line.
    fn to_pretty_json(&self) -> Option<String>;
}

impl ValueExt for Value {
    #[inline]
    fn decode<'de, T>(&'de self) -> Option<T>
    where
        T: Decode<'de, Text, musli::alloc::Global>,
    {
        musli::value::decode_text::<T>(self).ok()
    }

    #[inline]
    fn to_i64(&self) -> Option<i64> {
        self.decode::<i64>()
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

/// Write something down as a [`Value`], so a keyed row can hold it.
#[inline]
pub fn value_of<T>(value: &T) -> Option<Value>
where
    T: ?Sized + musli::Encode<musli::mode::Text>,
{
    musli::value::encode_text(value).ok()
}

/// A value read back out of a `*_config` table.
#[inline]
pub fn value_from_json(text: &str) -> Option<Value> {
    musli::json::from_str::<Value>(text).ok()
}

/// Stored as `1` and `2`, leaving zero as the "never written" sentinel that
/// [`Kind`] and [`Insertion`] reserve; anything else reads as `Input` rather
/// than failing the whole load.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(
    feature = "sqll",
    derive(::sqll::FromColumn, ::sqll::BindValue),
    sql(integer)
)]
pub enum Direction {
    #[cfg_attr(feature = "sqll", sql(value = 1, other))]
    #[musli(Text, name = "in")]
    Input,
    #[cfg_attr(feature = "sqll", sql(value = 2))]
    #[musli(Text, name = "out")]
    Output,
}

impl Direction {
    /// The direction something facing this one has.
    #[inline]
    pub fn opposite(self) -> Self {
        match self {
            Direction::Input => Direction::Output,
            Direction::Output => Direction::Input,
        }
    }

    /// The basis a port's name is built from, and a token in the route address
    /// [`RouteAddress`] writes. An identifier, not a word: the surface says
    /// which side of a plugin a port is on with [`Direction::long`].
    #[inline]
    pub fn port_name(self) -> &'static str {
        match self {
            Direction::Input => "input",
            Direction::Output => "output",
        }
    }

    /// The message this direction is named by where a whole word is read off
    /// the surface. A key rather than the word itself: this crate is the wire
    /// contract, and the word a person reads belongs to whatever language the
    /// surface is in. [`Direction::port_name`] is the identifier, and stays one.
    #[inline]
    pub fn long(self) -> &'static str {
        match self {
            Direction::Input => "direction-input",
            Direction::Output => "direction-output",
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

/// Where a signal is tapped, by a meter and analyzer, or by a bus route reading
/// its source, relative to the fader and the plugin chains around it.
///
/// `Default` is [`Insertion::Unknown`], the never-written sentinel, so a caller
/// that reaches for `Default` to mean "nobody has chosen yet" gets that rather
/// than a real tap. Somewhere that wants a particular point when nothing is
/// chosen names it -- [`DIRECT_OUT_INSERTION`] and [`TAKE_PLAYER_INSERTION`]
/// are the two the desk itself resolves to.
#[derive(Default, Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(
    feature = "sqll",
    derive(::sqll::FromColumn, ::sqll::BindValue),
    sql(integer)
)]
pub enum Insertion {
    #[cfg_attr(feature = "sqll", sql(value = 0, other))]
    #[musli(Text, name = "unknown")]
    #[default]
    Unknown,
    #[cfg_attr(feature = "sqll", sql(value = 1))]
    #[musli(Text, name = "pre")]
    PreFader,
    #[cfg_attr(feature = "sqll", sql(value = 2))]
    #[musli(Text, name = "pre-fx")]
    PreFaderEffects,
    #[cfg_attr(feature = "sqll", sql(value = 3))]
    #[musli(Text, name = "post")]
    PostFader,
    #[cfg_attr(feature = "sqll", sql(value = 4))]
    #[musli(Text, name = "post-fx")]
    PostFaderEffects,
}

/// How firmly a strip holds the applications its rules match. An app's
/// stream is linked by the session manager wherever its target points, so
/// rather than linking it as well (and the app playing to two places),
/// livemix points the app's target at the strip.
#[derive(Default, Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AppHold {
    /// Point the app at the strip when it appears or the rule changes; a
    /// move made elsewhere holds until then.
    #[default]
    #[musli(Text, name = "suggest")]
    Suggest,
    /// Keep the app pointed at the strip, pointing it back if it is moved.
    #[musli(Text, name = "enforce")]
    Enforce,
    /// Link the app directly and never touch its target.
    #[musli(Text, name = "link-directly")]
    LinkDirectly,
}

impl AppHold {
    /// Every mode, in the order a picker lists them.
    pub const ALL: [AppHold; 3] = [AppHold::Suggest, AppHold::Enforce, AppHold::LinkDirectly];

    /// The stored spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Suggest => "suggest",
            Self::Enforce => "enforce",
            Self::LinkDirectly => "link-directly",
        }
    }

    /// Read a stored value; anything unknown is `None`, and a missing row is
    /// [`AppHold::Suggest`].
    pub fn from_value(value: &Value) -> Option<Self> {
        let text = value.as_str()?;
        Self::ALL.into_iter().find(|hold| hold.as_str() == text)
    }

    /// The value it is stored as.
    pub fn to_value(self) -> Value {
        Value::from(String::from(self.as_str()))
    }
}

/// Where a plugin's detector reads, when it is keyed off another strip or off
/// an earlier plugin in its own chain.
///
/// A source is one or the other: `plugin` names a plugin in the same chain,
/// and then `port` is empty and `insertion` means nothing. `output` picks one
/// of that plugin's declared outputs; absent, it is what leaves the plugin.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct KeySource {
    pub port: PortId,
    pub insertion: Insertion,
    pub channels: ChannelMap,
    pub plugin: PluginId,
    #[musli(skip_default)]
    pub output: Option<u8>,
}

impl KeySource {
    /// Not keyed: the detector reads the plugin's own input.
    pub const NONE: KeySource = KeySource {
        port: PortId::EMPTY,
        insertion: Insertion::PostFader,
        channels: ChannelMap::AUTO,
        plugin: PluginId::EMPTY,
        output: None,
    };

    /// A key from `port`, tapped at `insertion`, folded by `channels`.
    #[inline]
    pub const fn new(port: PortId, insertion: Insertion, channels: ChannelMap) -> Self {
        Self {
            port,
            insertion,
            channels,
            plugin: PluginId::EMPTY,
            output: None,
        }
    }

    /// A key from what leaves `plugin`, an earlier plugin in the same chain,
    /// folded by `channels`.
    #[inline]
    pub const fn from_plugin(plugin: PluginId, channels: ChannelMap) -> Self {
        Self {
            port: PortId::EMPTY,
            insertion: Insertion::PostFader,
            channels,
            plugin,
            output: None,
        }
    }

    /// A key from one declared `output` of `plugin`, an earlier plugin in the
    /// same chain, folded by `channels`.
    #[inline]
    pub const fn from_output(plugin: PluginId, output: u8, channels: ChannelMap) -> Self {
        Self {
            port: PortId::EMPTY,
            insertion: Insertion::PostFader,
            channels,
            plugin,
            output: Some(output),
        }
    }

    /// Whether this names a source at all.
    #[inline]
    pub const fn is_keyed(self) -> bool {
        !self.port.is_empty() || !self.plugin.is_empty()
    }

    /// The plugin in the same chain this reads, where it reads one.
    #[inline]
    pub const fn source_plugin(self) -> Option<PluginId> {
        match self.plugin.is_empty() {
            true => None,
            false => Some(self.plugin),
        }
    }
}

/// **Where one of a plugin's inputs reads from when the chain is not feeding
/// it.** An input index and a [`KeySource`]: every input a plugin declares can
/// be keyed, so this says *which* one rather than assuming the detector.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct PluginKey {
    pub input: u8,
    pub port: PortId,
    pub insertion: Insertion,
    pub channels: ChannelMap,
    /// The earlier plugin in the same chain this input reads, or empty where
    /// it reads a strip.
    pub plugin: PluginId,
    /// Which of that plugin's declared outputs, where one is named rather than
    /// what leaves the plugin.
    #[musli(skip_default)]
    pub output: Option<u8>,
}

impl PluginKey {
    /// A key on `input` reading `port` at `insertion`, folded by `channels`.
    #[inline]
    pub const fn new(input: u8, port: PortId, insertion: Insertion, channels: ChannelMap) -> Self {
        Self {
            input,
            port,
            insertion,
            channels,
            plugin: PluginId::EMPTY,
            output: None,
        }
    }

    /// A key on `input` reading what leaves `plugin`, folded by `channels`.
    #[inline]
    pub const fn from_plugin(input: u8, plugin: PluginId, channels: ChannelMap) -> Self {
        Self {
            input,
            port: PortId::EMPTY,
            insertion: Insertion::PostFader,
            channels,
            plugin,
            output: None,
        }
    }

    /// A key on `input` reading one declared `output` of `plugin`, folded by
    /// `channels`.
    #[inline]
    pub const fn from_output(
        input: u8,
        plugin: PluginId,
        output: u8,
        channels: ChannelMap,
    ) -> Self {
        Self {
            input,
            port: PortId::EMPTY,
            insertion: Insertion::PostFader,
            channels,
            plugin,
            output: Some(output),
        }
    }

    /// A key on `input` reading `source`.
    #[inline]
    pub const fn with_source(input: u8, source: KeySource) -> Self {
        match (source.source_plugin(), source.output) {
            (Some(plugin), Some(output)) => {
                Self::from_output(input, plugin, output, source.channels)
            }
            (Some(plugin), None) => Self::from_plugin(input, plugin, source.channels),
            (None, _) => Self::new(input, source.port, source.insertion, source.channels),
        }
    }

    /// Whether this names a source at all.
    #[inline]
    pub const fn is_keyed(self) -> bool {
        self.source().is_keyed()
    }

    /// The plugin in the same chain this reads, where it reads one.
    #[inline]
    pub const fn source_plugin(self) -> Option<PluginId> {
        self.source().source_plugin()
    }

    /// The source alone, which is what the mixer keeps one copy of however many
    /// inputs read it.
    #[inline]
    pub const fn source(self) -> KeySource {
        match (self.plugin.is_empty(), self.output) {
            (true, _) => KeySource::new(self.port, self.insertion, self.channels),
            (false, Some(output)) => KeySource::from_output(self.plugin, output, self.channels),
            (false, None) => KeySource::from_plugin(self.plugin, self.channels),
        }
    }
}

/// **How many channels a plugin runs at.**
///
/// A plugin is handed a block of its own rather than the strip's, so it has a
/// width that need not be the strip's. Left alone it *follows* the strip, which
/// is what a plugin dropped on a mono channel and on a stereo one should each do
/// without being told; given a count it keeps that count wherever it is moved,
/// and the maps in [`ChainPorts`] say how the strip reaches it and how it
/// reaches the strip back.
#[derive(Default, Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, Hash)]
#[musli(transparent)]
pub struct PluginWidth(u8);

impl PluginWidth {
    /// As wide as the strip the plugin stands in.
    pub const FOLLOW: Self = Self(0);

    /// A width of its own, which is clamped to what the mixer can carry.
    #[inline]
    pub const fn fixed(channels: usize) -> Self {
        if channels == 0 {
            return Self::FOLLOW;
        }

        if channels > MAX_CHANNELS {
            return Self(MAX_CHANNELS as u8);
        }

        Self(channels as u8)
    }

    /// Whether the plugin is as wide as whatever it stands in.
    #[inline]
    pub const fn is_follow(self) -> bool {
        self.0 == 0
    }

    /// The width in effect for a plugin standing in a `host`-channel strip.
    #[inline]
    pub const fn resolve(self, host: usize) -> usize {
        if self.0 == 0 {
            if host > MAX_CHANNELS {
                return MAX_CHANNELS;
            }

            return host;
        }

        self.0 as usize
    }

    /// The stored form, where nothing said is the strip's own width.
    #[inline]
    pub const fn to_stored(self) -> i64 {
        self.0 as i64
    }

    /// The same, read back.
    #[inline]
    pub const fn from_stored(value: i64) -> Self {
        if value <= 0 {
            return Self::FOLLOW;
        }

        Self::fixed(value as usize)
    }
}

/// Plugin ports joined to the chain, indexed by the descriptor. Inputs read the
/// chain at the plugin; joined outputs sum into the onward chain. Each join has a
/// [`ChannelMap`]: strip-to-plugin for inputs, plugin-to-strip for outputs. An
/// unset map uses the natural fold between widths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct ChainPorts {
    pub inputs: u8,
    pub outputs: u8,
    pub input_channels: [ChannelMap; MAX_INPUTS],
    pub output_channels: [ChannelMap; MAX_OUTPUTS],
}

impl Default for ChainPorts {
    #[inline]
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl ChainPorts {
    /// How a plugin stands in a chain until somebody says otherwise: fed by the
    /// chain on every input it declares, and carrying it on with its main
    /// output alone -- the output at index zero, which every plugin has. The
    /// inputs are set wide because [`ChainPorts::trim`] cuts them back to what
    /// the plugin actually has.
    pub const DEFAULT: Self = Self {
        inputs: u8::MAX,
        outputs: 0b1,
        input_channels: [ChannelMap::AUTO; MAX_INPUTS],
        output_channels: [ChannelMap::AUTO; MAX_OUTPUTS],
    };

    /// Nothing joined either way: a plugin the chain runs past.
    pub const NONE: Self = Self {
        inputs: 0,
        outputs: 0,
        input_channels: [ChannelMap::AUTO; MAX_INPUTS],
        output_channels: [ChannelMap::AUTO; MAX_OUTPUTS],
    };

    /// The bit a port at `index` stands in, or nothing where the index is
    /// further along than a mask reaches.
    #[inline]
    const fn bit(index: usize) -> Option<u8> {
        if index >= u8::BITS as usize {
            return None;
        }

        Some(1 << index)
    }

    /// The mask for one side of the plugin.
    #[inline]
    pub const fn mask(self, side: Direction) -> u8 {
        match side {
            Direction::Input => self.inputs,
            Direction::Output => self.outputs,
        }
    }

    /// Whether the port at `index` on `side` is joined to the chain.
    #[inline]
    pub const fn joined(self, side: Direction, index: usize) -> bool {
        match Self::bit(index) {
            Some(bit) => self.mask(side) & bit != 0,
            None => false,
        }
    }

    /// The same ports with the one at `index` on `side` joined or taken off.
    #[inline]
    pub const fn join(self, side: Direction, index: usize, joined: bool) -> Self {
        let Some(bit) = Self::bit(index) else {
            return self;
        };

        let mask = self.mask(side);

        let mask = if joined { mask | bit } else { mask & !bit };

        match side {
            Direction::Input => Self {
                inputs: mask,
                ..self
            },
            Direction::Output => Self {
                outputs: mask,
                ..self
            },
        }
    }

    /// How the chain is wired to the port at `index` on `side`, channel by
    /// channel. [`ChannelMap::AUTO`] where nothing has been said, which is the
    /// natural fold between the strip's width and the plugin's.
    #[inline]
    pub fn channels(self, side: Direction, index: usize) -> ChannelMap {
        let maps: &[ChannelMap] = match side {
            Direction::Input => &self.input_channels,
            Direction::Output => &self.output_channels,
        };

        maps.get(index).copied().unwrap_or(ChannelMap::AUTO)
    }

    /// The same ports with that wiring replaced.
    #[inline]
    pub fn with_channels(mut self, side: Direction, index: usize, map: ChannelMap) -> Self {
        let maps: &mut [ChannelMap] = match side {
            Direction::Input => &mut self.input_channels,
            Direction::Output => &mut self.output_channels,
        };

        if let Some(slot) = maps.get_mut(index) {
            *slot = map;
        }

        self
    }

    /// Every map on one side, packed into one integer so a row can hold it. See
    /// [`ChainPorts::from_channel_bits`].
    #[inline]
    pub fn channel_bits(self, side: Direction) -> i64 {
        let maps: &[ChannelMap] = match side {
            Direction::Input => &self.input_channels,
            Direction::Output => &self.output_channels,
        };

        let mut bits = 0i64;

        for (index, map) in maps.iter().enumerate() {
            bits |= i64::from(map.to_bits()) << (index * 16);
        }

        bits
    }

    /// The same ports with one side's maps read back out of such an integer.
    #[inline]
    pub fn from_channel_bits(mut self, side: Direction, bits: i64) -> Self {
        let maps: &mut [ChannelMap] = match side {
            Direction::Input => &mut self.input_channels,
            Direction::Output => &mut self.output_channels,
        };

        for (index, map) in maps.iter_mut().enumerate() {
            *map = ChannelMap::from_bits((bits >> (index * 16)) as u16);
        }

        self
    }

    /// The same ports with everything a plugin does not declare cleared, so a
    /// mask stored against one kind of plugin cannot join a port of another,
    /// and a map kept against one cannot wire a port of another.
    #[inline]
    pub fn trim(self, inputs: usize, outputs: usize) -> Self {
        const fn keep(mask: u8, count: usize) -> u8 {
            if count >= u8::BITS as usize {
                return mask;
            }

            mask & (((1u16 << count) - 1) as u8)
        }

        let mut trimmed = Self {
            inputs: keep(self.inputs, inputs),
            outputs: keep(self.outputs, outputs),
            ..self
        };

        for (index, map) in trimmed.input_channels.iter_mut().enumerate() {
            if index >= inputs {
                *map = ChannelMap::AUTO;
            }
        }

        for (index, map) in trimmed.output_channels.iter_mut().enumerate() {
            if index >= outputs {
                *map = ChannelMap::AUTO;
            }
        }

        trimmed
    }

    /// Every joined port on one side, in index order.
    #[inline]
    pub fn ports(self, side: Direction) -> impl Iterator<Item = u8> {
        let mask = self.mask(side);
        (0..u8::BITS as u8).filter(move |index| mask & (1 << index) != 0)
    }
}

/// **Where a plugin output is delivered**, which is anything the strip hosting
/// it could reach: an output port, or a bus the way the strip's own send reaches
/// one.
///
/// **A bus is only reachable from an input port's chain**, and that is the
/// cycle's doing rather than a rule anybody chose: a bus takes its sources in
/// `mix_buses`, which is after `read_inputs` -- where an input port's chain runs
/// -- and at or before every other chain there is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[musli(Text, tag = "type")]
pub enum TapTarget {
    #[musli(Text, name = "port")]
    Port { id: PortId },
    #[musli(Text, name = "bus")]
    Bus { id: BusId },
}

impl Default for TapTarget {
    #[inline]
    fn default() -> Self {
        Self::Port { id: PortId::EMPTY }
    }
}

impl TapTarget {
    /// The port this delivers into, where it delivers into one.
    #[inline]
    pub const fn port(self) -> Option<PortId> {
        match self {
            TapTarget::Port { id } => Some(id),
            TapTarget::Bus { .. } => None,
        }
    }

    /// The bus this delivers into, where it delivers into one.
    #[inline]
    pub const fn bus(self) -> Option<BusId> {
        match self {
            TapTarget::Bus { id } => Some(id),
            TapTarget::Port { .. } => None,
        }
    }

    /// Whether this names a destination at all.
    #[inline]
    pub const fn is_routed(self) -> bool {
        match self {
            TapTarget::Port { id } => !id.is_empty(),
            TapTarget::Bus { id } => !id.is_empty(),
        }
    }
}

/// Where one of a plugin's outputs is delivered, beyond the chain it sits in.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct PluginTap {
    pub output: u8,
    pub to: TapTarget,
    pub channels: ChannelMap,
}

impl PluginTap {
    /// A tap of `output` into `to`, folded by `channels`.
    #[inline]
    pub const fn new(output: u8, to: TapTarget, channels: ChannelMap) -> Self {
        Self {
            output,
            to,
            channels,
        }
    }

    /// The same, into an output port, which is what most of them are.
    #[inline]
    pub const fn to_port(output: u8, id: PortId, channels: ChannelMap) -> Self {
        Self::new(output, TapTarget::Port { id }, channels)
    }

    /// Whether this tap names a destination at all.
    #[inline]
    pub const fn is_routed(self) -> bool {
        self.to.is_routed()
    }
}

/// Where a direct out reads its source until somebody moves it: as the channel
/// finally leaves the strip.
pub const DIRECT_OUT_INSERTION: Insertion = Insertion::PostFaderEffects;

/// Where a take player sums into its destination until somebody moves it: at
/// the head of the chain, where everything capturing that channel still hears
/// it. A capture at a stage runs before any injection made at that same stage,
/// so a player fed in at the last one reaches the output without reaching a
/// single capture on the way.
pub const TAKE_PLAYER_INSERTION: Insertion = Insertion::PreFader;

impl Insertion {
    /// Where a direct out carrying this reads, resolving the never-written
    /// sentinel to [`DIRECT_OUT_INSERTION`].
    #[inline]
    pub const fn direct_out(self) -> Self {
        match self {
            Insertion::Unknown => DIRECT_OUT_INSERTION,
            other => other,
        }
    }

    /// Where a take player carrying this feeds, resolving the never-written
    /// sentinel to [`TAKE_PLAYER_INSERTION`].
    #[inline]
    pub const fn take_player(self) -> Self {
        match self {
            Insertion::Unknown => TAKE_PLAYER_INSERTION,
            other => other,
        }
    }
}

impl Insertion {
    /// How this is stored, as an integer.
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
    #[inline]
    pub fn is_post_fader(self) -> bool {
        !matches!(self, Insertion::PreFader | Insertion::PreFaderEffects)
    }

    /// Whether this insertion point sits after the plugin chain on its own side
    /// of the fader.
    #[inline]
    pub fn has_effects(self) -> bool {
        matches!(
            self,
            Insertion::PreFaderEffects | Insertion::PostFaderEffects
        )
    }

    /// How many distinct points a signal can be tapped at.
    pub const TAPS: usize = 4;

    /// Which of the [`Insertion::TAPS`] points this one is.
    #[inline]
    pub fn tap_index(self) -> usize {
        (usize::from(self.is_post_fader()) << 1) | usize::from(self.has_effects())
    }

    /// The insertion point one of the [`Insertion::TAPS`] slots stands for.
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

    /// Restrict to the four real insertion points, preserving both FX points.
    /// Use this for strips with chains; [`Insertion::to_chain`] would silently fold
    /// their FX taps onto the adjacent plain taps.
    #[inline]
    pub fn to_tap(self) -> Insertion {
        Insertion::from_tap_index(self.tap_index())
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

    /// The message this insertion point is named by in front of a person. A key
    /// rather than the name itself: this crate is the wire contract, and the
    /// word a person reads belongs to whatever language the surface is in. Use
    /// [`Insertion::short`] where an identifier is wanted. The never-written
    /// sentinel reads as the plain post-fader point, which is the tap
    /// [`Insertion::tap_index`] and [`Insertion::to_chain`] also place it at.
    #[inline]
    pub fn label(self) -> &'static str {
        match self {
            Insertion::Unknown | Insertion::PostFader => "insertion-post-fader",
            Insertion::PreFader => "insertion-pre-fader",
            Insertion::PreFaderEffects => "insertion-pre-fader-fx",
            Insertion::PostFaderEffects => "insertion-post-fader-fx",
        }
    }
}

/// One plugin, as the chain-placement rules below see it.
pub trait ChainPlugin {
    fn plugin_id(&self) -> PluginId;
    fn insertion(&self) -> Insertion;
    fn set_insertion(&mut self, insertion: Insertion);
    fn set_order(&mut self, order: u32);
}

/// **Where the plugin an input listens to stands, seen from the plugin
/// listening.** Only a plugin earlier on the same side of the fader has run by
/// the time the listener does, so that is the one standing a key is heard in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyStanding {
    /// Earlier in the same chain: the key hears it.
    Earlier,
    /// Still in the chain, but not before the listener: the key hears nothing.
    NotBefore,
    /// No longer in the chain at all: the key hears nothing.
    Missing,
}

/// Where `source` stands relative to `listener` in one host's `chain`.
pub fn key_standing<P>(chain: &[P], listener: PluginId, source: PluginId) -> KeyStanding
where
    P: ChainPlugin,
{
    let find = |id: PluginId| chain.iter().position(|plugin| plugin.plugin_id() == id);

    let Some(from) = find(source) else {
        return KeyStanding::Missing;
    };

    let Some(to) = find(listener) else {
        return KeyStanding::NotBefore;
    };

    let side = |index: usize| chain[index].insertion().is_post_fader();

    match from < to && side(from) == side(to) {
        true => KeyStanding::Earlier,
        false => KeyStanding::NotBefore,
    }
}

/// **Whether a key off another plugin can be heard by `listener` in `chain`**:
/// its source runs earlier on the same side of the fader, and the output it
/// names, where it names one, is below the count `outputs` gives for the
/// source. A key off a strip holds here whatever it names.
pub fn feed_holds<P>(
    chain: &[P],
    listener: PluginId,
    source: KeySource,
    outputs: impl Fn(&P) -> usize,
) -> bool
where
    P: ChainPlugin,
{
    let Some(plugin) = source.source_plugin() else {
        return true;
    };

    if key_standing(chain, listener, plugin) != KeyStanding::Earlier {
        return false;
    }

    match source.output {
        None => true,
        Some(output) => chain
            .iter()
            .find(|p| p.plugin_id() == plugin)
            .is_some_and(|p| usize::from(output) < outputs(p)),
    }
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
            "unknown" => Ok(Insertion::Unknown),
            _ => Err(()),
        }
    }
}

/// The taps a strip's meters read, each shown as its own meter in signal
/// order.
///
/// **Never empty**: an empty set reads as [`MeterTaps::DEFAULT`], so a strip
/// always has a meter, and [`MeterTaps::primary`] (the tap nearest the output,
/// which spectrum analysis and controller meters read) always names one.
///
/// Written as the list of [`Insertion::short`] names it holds, in signal order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MeterTaps(u8);

impl MeterTaps {
    /// The single post-effects tap a strip meters at until somebody picks.
    pub const DEFAULT: Self = Self::single(Insertion::PostFaderEffects);

    /// Just the one tap.
    #[inline]
    pub const fn single(insertion: Insertion) -> Self {
        Self(1 << Self::index(insertion))
    }

    /// The taps `taps` names, [`MeterTaps::DEFAULT`] where it names none.
    pub fn of(taps: impl IntoIterator<Item = Insertion>) -> Self {
        let bits = taps
            .into_iter()
            .fold(0u8, |bits, tap| bits | (1 << Self::index(tap)));
        Self::from_bits(bits)
    }

    /// The taps as stored bits, one per [`Insertion::tap_index`].
    #[inline]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// The taps the low bits of `bits` name, [`MeterTaps::DEFAULT`] where
    /// they name none.
    #[inline]
    pub const fn from_bits(bits: u8) -> Self {
        let bits = bits & 0b1111;

        if bits == 0 { Self::DEFAULT } else { Self(bits) }
    }

    /// Whether the tap is selected.
    #[inline]
    pub const fn contains(self, insertion: Insertion) -> bool {
        self.0 & (1 << Self::index(insertion)) != 0
    }

    /// The same set with `insertion` added or taken away. Taking away the last
    /// tap leaves [`MeterTaps::DEFAULT`].
    #[inline]
    pub const fn with(self, insertion: Insertion, selected: bool) -> Self {
        let bit = 1 << Self::index(insertion);

        if selected {
            Self(self.0 | bit)
        } else {
            Self::from_bits(self.0 & !bit)
        }
    }

    /// The selected taps, in signal order.
    pub fn iter(self) -> impl Iterator<Item = Insertion> {
        Insertion::ALL
            .into_iter()
            .filter(move |&tap| self.contains(tap))
    }

    /// The selected tap nearest the output.
    #[inline]
    pub fn primary(self) -> Insertion {
        self.iter().last().unwrap_or(Insertion::PostFaderEffects)
    }

    /// The set as a keyed row holds it.
    pub fn to_value(self) -> Option<Value> {
        value_of(&self)
    }

    /// Read a stored list of tap names. Anything else, including the single
    /// integer tap an earlier desk wrote, is `None`.
    pub fn from_value(value: &Value) -> Option<Self> {
        value.as_sequence()?;
        value.decode()
    }

    #[inline]
    const fn index(insertion: Insertion) -> usize {
        match insertion {
            Insertion::PreFader => 0,
            Insertion::PreFaderEffects => 1,
            Insertion::PostFader => 2,
            Insertion::Unknown | Insertion::PostFaderEffects => 3,
        }
    }
}

impl Default for MeterTaps {
    #[inline]
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl<M> Encode<M> for MeterTaps
where
    M: 'static,
    Insertion: Encode<M>,
{
    type Encode = Self;

    const IS_BITWISE_ENCODE: bool = false;

    #[inline]
    fn encode<E>(&self, encoder: E) -> Result<(), E::Error>
    where
        E: Encoder<Mode = M>,
    {
        let mut taps = [Insertion::Unknown; Insertion::TAPS];
        let mut len = 0;

        for (slot, tap) in taps.iter_mut().zip(self.iter()) {
            *slot = tap;
            len += 1;
        }

        encoder.encode(taps.get(..len).unwrap_or_default())
    }

    #[inline]
    fn as_encode(&self) -> &Self::Encode {
        self
    }
}

impl<'de, M, A> Decode<'de, M, A> for MeterTaps
where
    M: 'static,
    A: Allocator,
    Insertion: Decode<'de, M, A>,
{
    const IS_BITWISE_DECODE: bool = false;

    #[inline]
    fn decode<D>(decoder: D) -> Result<Self, D::Error>
    where
        D: Decoder<'de, Mode = M, Allocator = A>,
    {
        let taps: Vec<Insertion> = decoder.decode()?;
        Ok(Self::of(taps.into_iter().map(Insertion::to_tap)))
    }
}

/// What a lane does with a take that does not fit where the lane feeds.
/// Summing down or spreading across is the default; refusing is an opt-out.
#[derive(Default, Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(
    feature = "sqll",
    derive(::sqll::FromColumn, ::sqll::BindValue),
    sql(integer)
)]
pub enum Fold {
    #[cfg_attr(feature = "sqll", sql(value = 0))]
    #[musli(Text, name = "refuse")]
    Refuse,
    #[cfg_attr(feature = "sqll", sql(value = 1, other))]
    #[musli(Text, name = "natural")]
    #[default]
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

    /// And back. Anything but an explicit refusal, a future or corrupt
    /// discriminant included, is the default.
    #[inline]
    pub const fn from_stored(value: i64) -> Self {
        match value {
            0 => Fold::Refuse,
            _ => Fold::Natural,
        }
    }
}

/// What the samples in a recording's file are.
#[derive(Default, Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(
    feature = "sqll",
    derive(::sqll::FromColumn, ::sqll::BindValue),
    sql(integer)
)]
pub enum SampleFormat {
    #[cfg_attr(feature = "sqll", sql(value = 0, other))]
    #[musli(Text, name = "float32")]
    #[default]
    Float32,
    #[cfg_attr(feature = "sqll", sql(value = 1))]
    #[musli(Text, name = "int16")]
    Int16,
    #[cfg_attr(feature = "sqll", sql(value = 2))]
    #[musli(Text, name = "int24")]
    Int24,
    #[cfg_attr(feature = "sqll", sql(value = 3))]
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

/// **What a lane takes off the point it taps**: samples, messages, or both.
///
/// A stored choice narrowed by the tap's configured capabilities through
/// [`TrackCapture::on`], so the desk and browser reach the same answer.
#[derive(Default, Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(
    feature = "sqll",
    derive(::sqll::FromColumn, ::sqll::BindValue),
    sql(integer)
)]
pub enum TrackCapture {
    #[cfg_attr(feature = "sqll", sql(value = 0, other))]
    #[musli(Text, name = "both")]
    #[default]
    Both,
    #[cfg_attr(feature = "sqll", sql(value = 1))]
    #[musli(Text, name = "audio")]
    Audio,
    #[cfg_attr(feature = "sqll", sql(value = 2))]
    #[musli(Text, name = "notes")]
    Notes,
}

impl TrackCapture {
    /// Every choice, in the order they are offered.
    pub const ALL: [TrackCapture; 3] =
        [TrackCapture::Both, TrackCapture::Audio, TrackCapture::Notes];

    /// Whether samples are asked for.
    #[inline]
    pub const fn audio(self) -> bool {
        matches!(self, TrackCapture::Both | TrackCapture::Audio)
    }

    /// Whether messages are asked for.
    #[inline]
    pub const fn notes(self) -> bool {
        matches!(self, TrackCapture::Both | TrackCapture::Notes)
    }

    /// **What this choice comes to at a point offering `audio` and `notes`**, as
    /// the pair `(audio, notes)`. Asking for a kind the point does not carry
    /// gets nothing rather than an error, which is what a lane pointed at a
    /// strip of the other kind has always done.
    #[inline]
    pub const fn on(self, audio: bool, notes: bool) -> (bool, bool) {
        (self.audio() && audio, self.notes() && notes)
    }

    /// A short, stable string for the choice.
    #[inline]
    pub const fn short(self) -> &'static str {
        match self {
            TrackCapture::Both => "both",
            TrackCapture::Audio => "audio",
            TrackCapture::Notes => "notes",
        }
    }

    /// How this is stored, as an integer; see [`Insertion::to_stored`] for why
    /// it is one conversion rather than one per home.
    #[inline]
    pub const fn to_stored(self) -> i64 {
        match self {
            TrackCapture::Both => 0,
            TrackCapture::Audio => 1,
            TrackCapture::Notes => 2,
        }
    }

    /// And back. **An unwritten key, and a discriminant from a build that is
    /// not this one, both read as [`TrackCapture::Both`]** — the answer that
    /// leaves every lane stored before this setting existed recording exactly
    /// what it recorded then, because a port offers one kind either way.
    #[inline]
    pub const fn from_stored(value: i64) -> Self {
        match value {
            1 => TrackCapture::Audio,
            2 => TrackCapture::Notes,
            _ => TrackCapture::Both,
        }
    }
}

/// Where a lane plays back, when that is not where it taps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct TrackFeed {
    pub target: TrackTarget,
    pub insertion: Insertion,
}

/// A track's audio layout; MIDI remains independent.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq)]
pub enum TrackAudioLayout {
    #[musli(Text, name = "none")]
    None,
    #[musli(Text, name = "mono")]
    Mono,
    #[musli(Text, name = "stereo")]
    Stereo,
}

impl TrackAudioLayout {
    pub const fn channels(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Mono => 1,
            Self::Stereo => 2,
        }
    }

    /// Missing database rows and tracks on no strip intentionally start in
    /// stereo; a track made on a strip takes that strip's layout.
    pub const MISSING: Self = Self::Stereo;

    pub const fn to_stored(self) -> i64 {
        match self {
            Self::None => 0,
            Self::Mono => 1,
            Self::Stereo => 2,
        }
    }

    pub const fn from_stored(value: i64) -> Option<Self> {
        match value {
            0 => Some(Self::None),
            1 => Some(Self::Mono),
            2 => Some(Self::Stereo),
            _ => Option::None,
        }
    }
}

/// The audio channel layout, independent of whether a strip supports MIDI.
#[derive(Default, Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(
    feature = "sqll",
    derive(::sqll::FromColumn, ::sqll::BindValue),
    sql(integer)
)]
pub enum Kind {
    #[cfg_attr(feature = "sqll", sql(value = 0, other))]
    #[musli(Text, name = "unknown")]
    Unknown,
    #[cfg_attr(feature = "sqll", sql(value = 1))]
    #[default]
    #[musli(Text, name = "mono")]
    Mono,
    #[cfg_attr(feature = "sqll", sql(value = 2))]
    #[musli(Text, name = "stereo")]
    Stereo,
    #[cfg_attr(feature = "sqll", sql(value = 3))]
    #[musli(Text, name = "none")]
    None,
}

impl Kind {
    /// The number of channels in this layout.
    #[inline]
    pub const fn channels(self) -> usize {
        match self {
            Kind::None => 0,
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
            Kind::None => "none",
        }
    }

    /// Restrict to the three selectable layouts. The sentinel resolves to
    /// [`Kind::Mono`], matching [`Kind::channels`] and the layout picker. Unlike
    /// [`Insertion`], layouts need no target-specific narrowing.
    #[inline]
    pub const fn to_layout(self) -> Kind {
        match self {
            Kind::Unknown => Kind::Mono,
            kind => kind,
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
            Kind::None => 3,
        }
    }

    /// And back. A future or corrupt discriminant decodes to the mono-behaving
    /// sentinel rather than failing the load.
    #[inline]
    pub const fn from_stored(value: i64) -> Self {
        match value {
            1 => Kind::Mono,
            2 => Kind::Stereo,
            3 => Kind::None,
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
            "none" => Ok(Kind::None),
            _ => Err(()),
        }
    }
}

/// The format of a transport endpoint or a recording.
#[derive(Default, Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(
    feature = "sqll",
    derive(::sqll::FromColumn, ::sqll::BindValue),
    sql(integer)
)]
pub enum Signal {
    #[cfg_attr(feature = "sqll", sql(value = 0, other))]
    #[default]
    #[musli(Text, name = "audio")]
    Audio,
    #[cfg_attr(feature = "sqll", sql(value = 1))]
    #[musli(Text, name = "midi")]
    Midi,
}

impl Signal {
    /// Whether this is a MIDI signal.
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

/// Independent audio and MIDI carries. Buses can sum samples and merge messages
/// side by side.
///
/// [`Carries::configured`] describes the chosen layout and MIDI flag and drives
/// strip appearance, even when nothing arrives. Only a channel configured for
/// neither greys out. The desk separately publishes effective carries from
/// routes, negotiated formats, playback and generators; those drive mixer passes,
/// not strip appearance.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Carries {
    pub audio: bool,
    pub events: bool,
}

impl Carries {
    /// **What a channel is set up to carry**, which is what its strip is drawn
    /// from. A port and a bus each answer this out of their own two fields.
    #[inline]
    pub const fn configured(kind: Kind, midi_enabled: bool) -> Self {
        Self {
            audio: kind.channels() != 0,
            events: midi_enabled,
        }
    }

    /// The capabilities of a single transport endpoint.
    #[inline]
    pub const fn of(signal: Signal) -> Self {
        match signal {
            Signal::Audio => Self {
                audio: true,
                events: false,
            },
            Signal::Midi => Self {
                audio: false,
                events: true,
            },
        }
    }

    /// Whether this carries nothing at all: no samples and no messages.
    #[inline]
    pub const fn is_empty(self) -> bool {
        !self.audio && !self.events
    }
}

impl Default for Carries {
    #[inline]
    fn default() -> Self {
        Self::of(Signal::Audio)
    }
}

/// The largest channel layout a port or bus can have.
pub const MAX_CHANNELS: usize = 2;

/// The most inputs any plugin declares. Here rather than in `dsp` — which is
/// where the descriptors are, and which re-exports both — because
/// [`ChainPorts`] keeps a map per port and so has to be able to say how many
/// there are.
pub const MAX_INPUTS: usize = 2;

/// The most outputs any plugin declares. See [`MAX_INPUTS`].
pub const MAX_OUTPUTS: usize = 3;

/// Which of a port's channels are inverted, one bit each.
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

    /// **Whether this map assigns nothing, at any width.** A route switched off
    /// at its last crossing resolves to this, and a route that delivers nowhere
    /// is not a route -- which is what lets it be told from
    /// [`ChannelMap::AUTO`], where nothing is said and the natural fold stands,
    /// without knowing the two widths it runs between.
    #[inline]
    pub const fn is_silent(self) -> bool {
        !self.is_auto() && self.0 & !CHANNEL_MAP_EXPLICIT == 0
    }

    /// Whether source channel `from` feeds bus channel `to`.
    #[inline]
    pub const fn get(self, from: usize, to: usize) -> bool {
        match Self::bit(from, to) {
            Some(bit) => self.0 & bit != 0,
            None => false,
        }
    }

    /// This map with the `from` -> `to` assignment set or cleared.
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
    pub const fn fold(from: usize, to: usize) -> Self {
        let mut bits = 0u16;
        let mut f = 0;

        while f < from && f < MAX_CHANNELS {
            let mut t = 0;

            while t < to && t < MAX_CHANNELS {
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

    /// **Whether any of the assignments one crosspoint covers is made**, which
    /// is what draws it as connected.
    pub fn covers(self, from: Option<usize>, to: Option<usize>, widths: (usize, usize)) -> bool {
        cross_span(from, widths.0).any(|f| cross_span(to, widths.1).any(|t| self.get(f, t)))
    }

    /// One crosspoint's rectangle of assignments, written on or off.
    pub fn crossed(
        self,
        from: Option<usize>,
        to: Option<usize>,
        widths: (usize, usize),
        on: bool,
    ) -> Self {
        let fold = ChannelMap::fold(widths.0, widths.1);
        let natural = fold.covers(from, to, widths);

        let mut out = self;

        for f in cross_span(from, widths.0) {
            for t in cross_span(to, widths.1) {
                out = out.with(f, t, on && (!natural || fold.get(f, t)));
            }
        }

        out
    }

    /// **The map a press on one crosspoint writes**, read against what that
    /// route is delivering now.
    pub fn toggled(self, from: Option<usize>, to: Option<usize>, widths: (usize, usize)) -> Self {
        let on = !self.covers(from, to, widths);

        if from.is_none() && to.is_none() {
            return if on {
                ChannelMap::AUTO
            } else {
                ChannelMap::NONE
            };
        }

        self.crossed(from, to, widths, on)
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

/// The channels one end of a crosspoint covers: the one it names, or the whole
/// of it where it has not been opened out.
fn cross_span(channel: Option<usize>, width: usize) -> core::ops::Range<usize> {
    match channel {
        Some(channel) => channel..channel + 1,
        None => 0..width,
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::FromColumn<'_> for ChannelMap {
    type Type = ::sqll::ty::Integer;

    #[inline]
    fn from_column(stmt: &::sqll::Statement, index: ::sqll::ty::Integer) -> ::sqll::Result<Self> {
        let value = i64::from_column(stmt, index)?;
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

/// The last MIDI 1.0 message a meter saw, packed small enough to ride the
/// meter frame beside the levels: how many bytes it had in the low byte, and
/// the first three of them above it. Zero is nothing played yet, and no real
/// message packs to zero because every one of them has a length.
///
/// Three bytes is the whole of MIDI 1.0's voice messages; a system exclusive
/// is longer and there is no short reading for one anyway, so only the head is
/// kept and [`MeterMessage::read`] answers `Unknown` for it.
#[derive(Debug, Default, Encode, Decode, Clone, Copy, PartialEq, Eq)]
#[musli(transparent)]
pub struct MeterMessage(u32);

/// How many bytes of a message ride a meter frame.
const METER_MESSAGE_BYTES: usize = 3;

impl MeterMessage {
    /// Pack the head of one message.
    pub fn of(data: &[u8]) -> Self {
        let mut packed = data.len().min(METER_MESSAGE_BYTES) as u32;

        for (index, &byte) in data.iter().take(METER_MESSAGE_BYTES).enumerate() {
            packed |= u32::from(byte) << (8 * (index + 1));
        }

        Self(packed)
    }

    /// Whether anything has been played at all.
    #[inline]
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The later of two messages: `next` wherever it says anything, and this
    /// one wherever it does not.
    #[inline]
    pub fn followed_by(self, next: Self) -> Self {
        match next.is_empty() {
            true => self,
            false => next,
        }
    }

    /// The packed word, for a lock-free cell to hold it in.
    #[inline]
    pub fn bits(self) -> u32 {
        self.0
    }

    /// And the way back.
    #[inline]
    pub fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    /// What it says.
    pub fn read(self) -> MidiMessage {
        let len = (self.0 & 0xff) as usize;

        let bytes = [
            (self.0 >> 8) as u8,
            (self.0 >> 16) as u8,
            (self.0 >> 24) as u8,
        ];

        match bytes.get(..len.min(METER_MESSAGE_BYTES)) {
            Some(data) => MidiMessage::read(data),
            None => MidiMessage::Unknown,
        }
    }
}

/// Everything one target's meters read: a level per channel, how hard it was
/// last played, and the message that was played.
#[derive(Debug, Default, Encode, Decode, Clone, Copy, PartialEq)]
#[musli(Binary, packed)]
pub struct MeterLevels {
    pub left: f32,
    pub right: f32,
    #[musli(default)]
    pub midi: f32,
    #[musli(default)]
    pub message: MeterMessage,
}

impl MeterLevels {
    /// Levels for a single-channel target.
    #[inline]
    pub const fn mono(level: f32) -> Self {
        Self {
            left: level,
            right: 0.0,
            midi: 0.0,
            message: MeterMessage(0),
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
                musli::display::encode(self, encoder)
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
                musli::display::decode(decoder)
            }
        }

        impl fmt::Display for $name {
            #[inline]
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.as_prop_value())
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
        Aux(AuxPort),
        #[prop = "UNKNOWN", value = 0, title = "No Channel", repr = "?"]
        #[default]
        Unknown,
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
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Style {
    pub color: Color,
    pub text_color: Color,
}

impl Style {
    /// A style with neither half chosen.
    pub const EMPTY: Style = Style::new(Color::EMPTY, Color::EMPTY);

    #[inline]
    pub const fn new(color: Color, text_color: Color) -> Self {
        Self { color, text_color }
    }

    /// The custom properties a port or a bus is drawn with. A glyph reading
    /// this is handed `currentColor`, since `icon` otherwise falls back to the
    /// body text colour, which is chosen against the panel rather than
    /// against this surface; the four meaning-carrying modifiers keep their
    /// own. Text has the same trap, but a descendant that sets its own
    /// `color` has to opt back in where it happens: see `.session-option` in
    /// `_sessions.scss`.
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
    pub fn set_config(&mut self, field: ConfigField, value: &Value) -> bool {
        let target = match field {
            ConfigField::Color => &mut self.color,
            ConfigField::TextColor => &mut self.text_color,
            _ => return false,
        };

        match value.decode::<Color>() {
            Some(color) if color != *target => {
                *target = color;
                true
            }
            _ => false,
        }
    }

    /// **One colour strategy for everything on the desk that has one.**
    pub fn seeded(seed: u64) -> Style {
        /// The golden angle as a turn, in sixty-four bit fixed point: the step
        /// whose multiples are furthest from repeating.
        const GOLDEN: u64 = 0x9E37_79B9_7F4A_7C15;
        /// Where the run starts, which is 199 degrees: the same teal it always
        /// started on, now given as its distance along [`Style::BANDS`].
        const FIRST: f64 = (23.0 + (199.0 - 130.0)) / Style::BAND_SPAN as f64;

        let turn = seed.wrapping_mul(GOLDEN);

        let turn = (turn >> 11) as f64 / (1u64 << 53) as f64;

        Style::of_hue(Style::band_hue((FIRST + turn).fract()))
    }

    /// The arcs of the wheel a band the desk chooses may sit in: everything
    /// except a margin either side of the six hues it spells a meaning in - the
    /// primary, danger, warning, success, record and solo, which between them
    /// hold the reds, the yellows, the greens and the magentas. A seeded band
    /// landing on one of those reads as a signal it is not. Starts and spans,
    /// in degrees, in order and never overlapping.
    pub const BANDS: [(f32, f32); 2] = [(73.0, 23.0), (130.0, 173.0)];

    /// How much wheel [`Style::BANDS`] leaves, which is what a position is
    /// measured along.
    pub const BAND_SPAN: f32 = 196.0;

    /// Place a position in `0.0..1.0` on the arcs [`Style::BANDS`] leaves.
    fn band_hue(at: f64) -> f32 {
        let mut left = at.rem_euclid(1.0) as f32 * Style::BAND_SPAN;
        let mut hue = Style::BAND_END;

        for (start, span) in Style::BANDS {
            if left < span {
                hue = start + left;
                break;
            }

            left -= span;
        }

        hue
    }

    /// Where the last arc runs out, which is what a position past the end
    /// answers rather than an index that is not there.
    const BAND_END: f32 = 303.0;

    /// The band of one hue, at the saturation and lightness the desk draws
    /// every colour it chooses at, with the ink that reads on it.
    pub fn of_hue(hue: f32) -> Style {
        /// How much colour is in a band. Two neighbouring hues are still told
        /// apart at a glance, and a wall of these no longer outshouts the mute,
        /// solo and record beneath them, which is what a band is for.
        const SATURATION: f32 = 0.45;
        /// How light. Chosen against the ink rather than for its own sake: dark
        /// text on this is legible at the size a strip's name is written.
        const LIGHTNESS: f32 = 0.68;

        Style::new(Color::of_hsl(hue, SATURATION, LIGHTNESS), Style::INK)
    }

    /// What a name is written in on a band the desk chose.
    pub const INK: Color = Color::new(0x10, 0x14, 0x18, 0xff);

    /// One half of the pair in the form it is stored in, or `None` where that
    /// half was never chosen: a missing row is what loads as
    /// [`Color::EMPTY`].
    pub fn config(&self, field: ConfigField) -> Option<String> {
        let color = match field {
            ConfigField::Color => self.color,
            ConfigField::TextColor => self.text_color,
            _ => return None,
        };

        if color == Color::EMPTY {
            return None;
        }

        Some(color.to_string())
    }

    /// Forget one half of the pair, reporting whether it had been chosen.
    pub fn forget(&mut self, field: ConfigField) -> bool {
        let target = match field {
            ConfigField::Color => &mut self.color,
            ConfigField::TextColor => &mut self.text_color,
            _ => return false,
        };

        mem::replace(target, Color::EMPTY) != Color::EMPTY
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
    pub fn of_hsl(hue: f32, saturation: f32, lightness: f32) -> Self {
        let hue = hue.rem_euclid(360.0);
        let saturation = saturation.clamp(0.0, 1.0);
        let lightness = lightness.clamp(0.0, 1.0);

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
        musli::display::encode(self, encoder)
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
        musli::display::decode(decoder)
    }
}

mod protocol;
pub use self::protocol::*;

#[cfg(test)]
mod tests {
    use core::str::FromStr;

    #[test]
    fn restart_response_round_trips_success_and_refusal() {
        for response in [
            super::RestartResponse { refusal: None },
            super::RestartResponse {
                refusal: Some(super::RestartRefusal::LaunchFailed),
            },
        ] {
            let bytes = musli::descriptive::to_vec(&response).unwrap();
            let back: super::RestartResponse = musli::descriptive::from_slice(&bytes).unwrap();
            assert_eq!(back, response);
        }
    }

    #[test]
    fn every_autostart_refusal_round_trips_on_wire() {
        for refusal in [
            super::AutostartRefusal::Unsupported,
            super::AutostartRefusal::ResolvingExecutable,
            super::AutostartRefusal::CreatingDirectory,
            super::AutostartRefusal::WritingEntry,
            super::AutostartRefusal::RemovingEntry,
            super::AutostartRefusal::Failed,
        ] {
            let response = super::SetAutostartResponse {
                refusal: Some(refusal),
            };
            let bytes = musli::descriptive::to_vec(&response).unwrap();
            let back: super::SetAutostartResponse = musli::descriptive::from_slice(&bytes).unwrap();
            assert_eq!(back, response);
        }
    }

    use super::{
        ActionRefusal, AddGraphLinkRequest, AddPortRequest, BusId, Carries, Channel, ChannelMap,
        Color, ConfigField, DEFAULT_SPECTRUM_BANDS, DcaId, Direction, FileIssue, FileOutcome,
        GraphLinkId, GraphLinkUpdatedEvent, HealthEvent, Insertion, JoinSessionResponse, Kind,
        Layout, LinkTarget, MAX_CHANNELS, MeterMessage, MeterTaps, MidiControlKind, MidiMessage,
        MixId, PEAK_BUCKET, PEAK_LEVELS, ParseRawIdError, PluginId, PortId, PortUpdatedEvent,
        RawId, Realtime, RecordingHistoryAction, RecordingHistoryDetail, RecordingHistoryEntry,
        RecordingHistoryOutcome, RecordingHistoryResponse, RemoveRetiredTake, RemoveRetiredTakes,
        RemoveSessionResponse, RestoreRetiredTake, RetiredTakeResponse, RevealRefusal,
        RevealResponse, Rule, SampleTarget, SendToSessionResponse, SessionId, SessionItem,
        SessionRefusal, SetAutostartResponse, SetSessionConfigResponse, Signal, StateEvent, Style,
        SurfaceId, TrackActionRefusal, TrackActionResponse, TrackBatchResponse, TrackCapture,
        TrackTarget, ValueExt, WaveformOutcome, WindowId, peak_bucket, peak_level, spectrum_band,
        value_from_json,
    };

    #[test]
    fn recording_restore_operation_round_trips_filename_and_indeterminate_progress() {
        let event = super::RecordingOperationsEvent {
            revision: 1,
            operations: vec![super::RecordingOperation {
                id: 1,
                file: Some("plain-name.wav".into()),
                recording_id: super::RecordingId::new(7),
                action: super::RecordingHistoryAction::Restored,
                started: 100,
                progress: None,
                outcome: None,
                detail: None,
            }],
        };
        let bytes = musli::descriptive::to_vec(&event).unwrap();
        assert_eq!(
            musli::descriptive::from_slice::<super::RecordingOperationsEvent>(&bytes).unwrap(),
            event
        );
    }

    #[test]
    fn a_choice_of_kinds_is_narrowed_by_the_tap() {
        let port = TrackTarget::Port { id: PortId::new(1) };
        let bus = TrackTarget::Bus { id: BusId::new(1) };

        let audio = |_| Some(Carries::configured(Kind::Mono, false));
        let midi = |_| Some(Carries::configured(Kind::None, true));

        assert_eq!(port.offers(audio), (true, false));
        assert_eq!(port.offers(midi), (false, true));
        assert_eq!(
            port.offers(|_| Some(Carries::configured(Kind::Stereo, true))),
            (true, true)
        );
        assert_eq!(
            port.offers(|_| Some(Carries::configured(Kind::None, false))),
            (false, false)
        );
        assert_eq!(port.offers(|_| None), (false, false));
        assert_eq!(bus.offers(audio), (true, true));

        for choice in TrackCapture::ALL {
            let (a, n) = port.offers(audio);
            assert_eq!(
                choice.on(a, n),
                (choice.audio(), false),
                "an audio port offers samples and nothing else"
            );

            for kind in [Kind::None, Kind::Mono, Kind::Stereo] {
                for midi_enabled in [false, true] {
                    let (audio, notes) =
                        port.offers(|_| Some(Carries::configured(kind, midi_enabled)));
                    assert_eq!(
                        choice.on(audio, notes),
                        (
                            choice.audio() && kind != Kind::None,
                            choice.notes() && midi_enabled
                        )
                    );
                }
            }
        }

        let (a, n) = bus.offers(audio);

        assert_eq!(TrackCapture::Both.on(a, n), (true, true));
        assert_eq!(TrackCapture::Audio.on(a, n), (true, false));
        assert_eq!(TrackCapture::Notes.on(a, n), (false, true));
    }

    #[test]
    fn reveal_responses_round_trip_descriptively() {
        for refusal in [
            None,
            Some(RevealRefusal::MissingDirectory),
            Some(RevealRefusal::MissingRecording),
            Some(RevealRefusal::LaunchFailed),
        ] {
            let response = RevealResponse {
                revealed: refusal.is_none(),
                refusal,
            };
            let bytes = musli::descriptive::to_vec(&response).unwrap();
            let back: RevealResponse = musli::descriptive::from_slice(&bytes).unwrap();
            assert_eq!(back, response);
        }
    }

    #[test]
    fn track_action_responses_round_trip_descriptively() {
        let all = vec![
            TrackActionRefusal::Missing,
            TrackActionRefusal::Recording,
            TrackActionRefusal::NotAdjacent,
            TrackActionRefusal::Outside,
            TrackActionRefusal::DifferentTrack,
        ];
        let one = TrackActionResponse {
            applied: false,
            refusal: Some(TrackActionRefusal::Recording),
        };
        let batch = TrackBatchResponse {
            applied: 1,
            refused: all.len() as u32,
            refusals: all.clone(),
        };
        let one_back: TrackActionResponse = musli::descriptive::from_slice(
            &musli::descriptive::to_vec(&one).expect("track response encodes"),
        )
        .expect("track response decodes");
        let batch_back: TrackBatchResponse = musli::descriptive::from_slice(
            &musli::descriptive::to_vec(&batch).expect("batch response encodes"),
        )
        .expect("batch response decodes");
        assert_eq!(one_back.applied, one.applied);
        assert_eq!(one_back.refusal, one.refusal);
        assert_eq!(batch_back.applied, batch.applied);
        assert_eq!(batch_back.refused, batch.refused);
        assert_eq!(batch_back.refusals, batch.refusals);
        assert_eq!(batch_back.refusals, all);
    }

    #[test]
    fn autostart_refusals_are_stable_wire_values() {
        let response = SetAutostartResponse {
            refusal: Some(super::AutostartRefusal::WritingEntry),
        };
        let bytes = musli::descriptive::to_vec(&response).unwrap();
        let decoded: SetAutostartResponse = musli::descriptive::from_slice(&bytes).unwrap();
        assert_eq!(decoded, response);
    }

    #[test]
    fn session_responses_keep_success_and_refusal_distinct() {
        let refused = SessionRefusal::Missing;
        assert_eq!(
            (JoinSessionResponse {
                joined: false,
                refusal: Some(refused),
            })
            .refusal,
            Some(SessionRefusal::Missing)
        );
        assert!(
            (SetSessionConfigResponse {
                changed: true,
                refusal: None,
            })
            .refusal
            .is_none()
        );
        assert!(
            (RemoveSessionResponse {
                removed: true,
                refusal: None,
            })
            .refusal
            .is_none()
        );
    }

    #[test]
    fn session_responses_round_trip_on_descriptive_wire() {
        let join = JoinSessionResponse {
            joined: false,
            refusal: Some(SessionRefusal::Missing),
        };
        let config = SetSessionConfigResponse {
            changed: true,
            refusal: None,
        };
        let remove = RemoveSessionResponse {
            removed: false,
            refusal: Some(SessionRefusal::Invalid),
        };
        let send = SendToSessionResponse {
            landed: Some(SessionItem::Mix { id: MixId::new(7) }),
            refusal: None,
        };

        let join_back: JoinSessionResponse = musli::descriptive::from_slice(
            &musli::descriptive::to_vec(&join).expect("join response encodes"),
        )
        .expect("join response decodes");
        let config_back: SetSessionConfigResponse = musli::descriptive::from_slice(
            &musli::descriptive::to_vec(&config).expect("config response encodes"),
        )
        .expect("config response decodes");
        let remove_back: RemoveSessionResponse = musli::descriptive::from_slice(
            &musli::descriptive::to_vec(&remove).expect("remove response encodes"),
        )
        .expect("remove response decodes");
        let send_back: SendToSessionResponse = musli::descriptive::from_slice(
            &musli::descriptive::to_vec(&send).expect("send response encodes"),
        )
        .expect("send response decodes");

        assert_eq!(join_back.refusal, Some(SessionRefusal::Missing));
        assert!(join_back.joined == join.joined);
        assert_eq!(config_back.changed, config.changed);
        assert_eq!(remove_back.refusal, Some(SessionRefusal::Invalid));
        assert_eq!(remove_back.removed, remove.removed);
        assert_eq!(send_back.landed, send.landed);
        assert_eq!(send_back.refusal, send.refusal);
    }

    /// **A stored choice reads back as itself, and anything else reads as
    /// both.** A key nothing wrote and a discriminant from another build are
    /// the same case, and the answer to both is what a lane did before the
    /// setting existed.
    #[test]
    fn a_stored_choice_of_kinds_reads_back() {
        for choice in TrackCapture::ALL {
            assert_eq!(TrackCapture::from_stored(choice.to_stored()), choice);
        }

        assert_eq!(TrackCapture::from_stored(7), TrackCapture::Both);
        assert_eq!(TrackCapture::from_stored(-1), TrackCapture::Both);
        assert_eq!(TrackCapture::default(), TrackCapture::Both);
    }

    /// **A message packed for a meter frame reads back as the message it was.**
    /// The reading on a MIDI strip is drawn from this and nothing else, so a
    /// packing that lost a byte would name a note nobody played.
    #[test]
    fn a_message_riding_the_meter_frame_reads_back() {
        let note = MeterMessage::of(&[0x92, 60, 96]);

        assert!(!note.is_empty());

        assert_eq!(
            note.read(),
            MidiMessage::Voice {
                control: super::MidiControl {
                    channel: 2,
                    kind: MidiControlKind::Note,
                    number: 60,
                },
                value: 96,
                held: true,
            }
        );

        let program = MeterMessage::of(&[0xc0, 5]);

        assert_eq!(
            program.read(),
            MidiMessage::Voice {
                control: super::MidiControl {
                    channel: 0,
                    kind: MidiControlKind::Program,
                    number: 0,
                },
                value: 5,
                held: false,
            }
        );

        assert_eq!(
            MeterMessage::of(&[0xf8]).read(),
            MidiMessage::System { status: 0xf8 }
        );
    }

    /// **Nothing played is nothing said**, and a message never packs to the
    /// same word: a length of zero is what says the target has been silent, and
    /// every real message has a length.
    #[test]
    fn a_target_that_has_heard_nothing_says_so() {
        assert!(MeterMessage::default().is_empty());
        assert_eq!(MeterMessage::default().read(), MidiMessage::Unknown);

        assert!(MeterMessage::of(&[]).is_empty());

        for status in [0x80u8, 0x90, 0xb0, 0xc0, 0xd0, 0xe0, 0xf0, 0xff] {
            assert!(!MeterMessage::of(&[status]).is_empty());
            assert!(!MeterMessage::of(&[status, 0, 0]).is_empty());
        }
    }

    /// **Only the head of a long message is kept**, and what is kept still says
    /// how long it was rather than pretending the tail was there.
    #[test]
    fn a_message_too_long_to_carry_keeps_its_head() {
        let sysex = MeterMessage::of(&[0xf0, 0x7e, 0x00, 0x06, 0x01, 0xf7]);

        assert!(!sysex.is_empty());
        assert_eq!(sysex.read(), MidiMessage::System { status: 0xf0 });
    }

    /// **The colour rule, which is one rule.**
    #[test]
    fn a_seeded_colour_varies_only_in_its_hue() {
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

            assert!((saturation - 0.45).abs() < 0.01, "{saturation}");
            assert!((lightness - 0.68).abs() < 0.01, "{lightness}");

            assert_eq!(style.text_color, Style::INK);
            assert_eq!(style.color.alpha(), 0xff);
        }

        for (i, a) in styles.iter().enumerate() {
            for b in &styles[i + 1..] {
                assert_ne!(a.color, b.color);
            }
        }
    }

    /// **A band the desk chooses never lands where a meaning already lives.**
    /// The arcs are read back as hues rather than trusted, because a span that
    /// does not add up to `BAND_SPAN` would silently push every later band off
    /// its arc and into a reserved one.
    #[test]
    fn a_seeded_band_keeps_off_the_reserved_arcs() {
        fn hue(color: Color) -> f32 {
            let (r, g, b) = (
                color.red() as f32 / 255.0,
                color.green() as f32 / 255.0,
                color.blue() as f32 / 255.0,
            );

            let max = r.max(g).max(b);
            let min = r.min(g).min(b);
            let chroma = max - min;

            if chroma == 0.0 {
                return 0.0;
            }

            let hue = if max == r {
                (g - b) / chroma
            } else if max == g {
                (b - r) / chroma + 2.0
            } else {
                (r - g) / chroma + 4.0
            };

            (hue * 60.0).rem_euclid(360.0)
        }

        let span = Style::BANDS.iter().map(|&(_, span)| span).sum::<f32>();

        assert!(
            (span - Style::BAND_SPAN).abs() < 0.001,
            "the arcs span {span} where BAND_SPAN says {}",
            Style::BAND_SPAN
        );

        for seed in 0..4096u64 {
            let drawn = hue(Style::seeded(seed).color);

            let on = Style::BANDS
                .iter()
                .any(|&(start, span)| drawn >= start - 0.5 && drawn <= start + span + 0.5);

            assert!(on, "{seed} came out at {drawn} degrees, off every arc");
        }
    }

    /// **A seed is usually an identifier, and an identifier fills the word.**
    #[test]
    fn identifiers_are_coloured_apart_and_not_all_red() {
        let seeds = [
            0x0123_4567_89ab_cdef,
            0xfedc_ba98_7654_3210,
            0x8000_0000_0000_0007,
            0xffff_ffff_ffff_ffff,
            0x1234_5678_9abc_def0,
            0x5555_5555_5555_5555,
        ];

        let styles = seeds.map(Style::seeded);

        let red = Style::of_hue(0.0);

        for (seed, style) in seeds.iter().zip(&styles) {
            assert_ne!(style.color, red.color, "{seed:#x} came out the fault's red");
        }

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

        assert_eq!(
            Color::of_hsl(200.0, 0.0, 0.5),
            Color::new(0x80, 0x80, 0x80, 0xff)
        );
    }

    /// **A sendable thing is its row, and the row is read back the one way.**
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
    #[test]
    fn an_inactive_input_is_reported_without_being_a_fault() {
        let health = HealthEvent {
            input_inactive: 7,
            ..HealthEvent::default()
        };

        assert_eq!(health.total(), 0);
        assert!(health.is_clean());

        let mut merged = health;
        merged.merge(&health);
        assert_eq!(merged.input_inactive, 14);
        assert_eq!(merged.since(&health).input_inactive, 7);

        let stalled = HealthEvent {
            input_xruns: 1,
            ..health
        };

        assert_eq!(stalled.total(), 1);
    }

    /// **An identifier is written as what it is called.**
    #[test]
    fn an_identifier_is_stored_as_the_text_it_prints_as() {
        let id = PortId::new(0x0102_0304_0506_0708);

        let json = musli::json::to_string(&id).expect("an identifier encodes");
        assert_eq!(json, format!("\"{id}\""));

        let back: PortId = musli::json::from_str(&json).expect("and decodes");
        assert_eq!(back, id);

        assert!(musli::json::from_str::<PortId>("\"nope\"").is_err());

        let bytes = musli::descriptive::to_vec(&id).expect("an identifier encodes");
        let back: PortId = musli::descriptive::from_slice(&bytes).expect("and decodes");
        assert_eq!(back, id);
        assert_eq!(
            musli::descriptive::from_slice::<u64>(&bytes).expect("as a number"),
            id.get()
        );
    }

    #[test]
    fn retired_take_responses_survive_descriptive_wire() {
        let _: core::marker::PhantomData<RetiredTakeResponse> = core::marker::PhantomData::<
            <RestoreRetiredTake as musli_web::api::Endpoint>::Response<'static>,
        >;
        let _: core::marker::PhantomData<RetiredTakeResponse> = core::marker::PhantomData::<
            <RemoveRetiredTake as musli_web::api::Endpoint>::Response<'static>,
        >;
        let _: core::marker::PhantomData<RetiredTakeResponse> = core::marker::PhantomData::<
            <RemoveRetiredTakes as musli_web::api::Endpoint>::Response<'static>,
        >;

        for refusal in [
            None,
            Some(ActionRefusal::Missing),
            Some(ActionRefusal::Failed),
        ] {
            let response = RetiredTakeResponse { refusal };
            let bytes = musli::descriptive::to_vec(&response).expect("response encodes");
            let back: RetiredTakeResponse =
                musli::descriptive::from_slice(&bytes).expect("response decodes");
            assert_eq!(back.refusal, refusal);
        }
    }

    /// **Every rule survives the wire, including the two empty ones.**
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
                target: LinkTarget::Port { channel: 0 },
                rule: rule.clone(),
            };

            let bytes = musli::descriptive::to_vec(&request).expect("a rule encodes");

            let back = musli::descriptive::from_slice::<AddGraphLinkRequest>(&bytes)
                .unwrap_or_else(|e| panic!("{rule} does not survive the wire: {e}"));

            assert_eq!(back.rule, rule);

            let event = StateEvent::GraphLinkUpdated(GraphLinkUpdatedEvent {
                id: GraphLinkId::new(1),
                port: PortId::new(1),
                target: LinkTarget::Node {
                    layout: Layout::From { channel: 1 },
                },
                direction: Direction::Input,
                rule: rule.clone(),
                enabled: true,
                exclusive: false,
                failed: false,
                links_itself: false,
                also_linked: Vec::new(),
            });

            let bytes = musli::descriptive::to_vec(&event).expect("an event encodes");

            musli::descriptive::from_slice::<StateEvent>(&bytes)
                .unwrap_or_else(|e| panic!("an event carrying {rule} does not survive: {e}"));
        }
    }

    /// An empty rule writes its empty list rather than leaving it out, so there
    /// is one spelling of a rule and not two.
    #[test]
    fn an_empty_rule_writes_its_empty_list() {
        assert_eq!(
            Rule::always().to_json().as_deref(),
            Ok("{\"type\":\"all\",\"rules\":[]}")
        );
        assert_eq!(
            Rule::never().to_json().as_deref(),
            Ok("{\"type\":\"any\",\"rules\":[]}")
        );
    }

    /// **A stored value is read by decoding it**, which is what lets a type say
    /// once — in its own `Text` decoder — how it is written down, instead of
    /// each reader spelling the same conversion out by hand.
    #[test]
    fn a_stored_value_is_read_by_decoding_it() {
        let channel = value_from_json("\"FL\"").expect("a stored channel");
        assert_eq!(channel.decode::<Channel>(), Some(Channel::FrontLeft));

        let color = value_from_json("\"#336699ff\"").expect("a stored colour");
        assert_eq!(
            color.decode::<Color>(),
            Some(Color::new(0x33, 0x66, 0x99, 0xff))
        );

        let whole = value_from_json("120").expect("a stored number");
        assert_eq!(whole.decode::<i64>(), Some(120));
        assert_eq!(whole.as_f64(), Some(120.0));

        assert_eq!(whole.decode::<Channel>(), None);
    }

    /// **What an identifier prints as is what it parses from.**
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

        let a = PortId::new(1).to_string();
        let b = PortId::new(2).to_string();
        assert_ne!(a, b);
        assert_ne!(a.parse::<PortId>().ok(), b.parse::<PortId>().ok());
    }

    /// **Anything that is not a whole identifier is refused, not rounded off.**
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
        assert_eq!("0x".parse::<RawId>(), Err(ParseRawIdError::InvalidId));
        assert_eq!("0xzz".parse::<RawId>(), Err(ParseRawIdError::InvalidId));
        assert_eq!("0x2A".parse::<RawId>(), Err(ParseRawIdError::InvalidId));
        assert_eq!(
            "0x11223344556677889".parse::<RawId>(),
            Err(ParseRawIdError::InvalidId)
        );
    }

    /// **A strip's meter taps are a set that is never empty**, listed in
    /// signal order, and the analyzer reads the one nearest the output.
    #[test]
    fn meter_taps_are_a_never_empty_set_in_signal_order() {
        let taps = MeterTaps::of([Insertion::PostFader, Insertion::PreFader]);
        assert_eq!(
            taps.iter().collect::<Vec<_>>(),
            vec![Insertion::PreFader, Insertion::PostFader]
        );
        assert_eq!(taps.primary(), Insertion::PostFader);

        assert_eq!(MeterTaps::of([]), MeterTaps::DEFAULT);
        assert_eq!(MeterTaps::from_bits(0), MeterTaps::DEFAULT);
        assert_eq!(
            MeterTaps::single(Insertion::PreFader).with(Insertion::PreFader, false),
            MeterTaps::DEFAULT
        );
        assert_eq!(MeterTaps::DEFAULT.primary(), Insertion::PostFaderEffects);
        assert_eq!(
            MeterTaps::of([Insertion::Unknown]),
            MeterTaps::single(Insertion::PostFaderEffects)
        );

        for bits in 1..16u8 {
            let taps = MeterTaps::from_bits(bits);
            assert_eq!(taps.bits(), bits);
            assert_eq!(MeterTaps::of(taps.iter()), taps);
        }
    }

    /// **Meter taps are written as the names of the taps**, both on the wire
    /// and in a keyed row, and anything else stored there is not read as one.
    #[test]
    fn meter_taps_round_trip_as_their_names() {
        let taps = MeterTaps::of([Insertion::PreFaderEffects, Insertion::PostFaderEffects]);

        let json = musli::json::to_string(&taps).unwrap();
        assert_eq!(json, r#"["pre-fx","post-fx"]"#);
        assert_eq!(musli::json::from_str::<MeterTaps>(&json).unwrap(), taps);

        let value = taps.to_value().unwrap();
        assert_eq!(value.to_json().as_deref(), Some(r#"["pre-fx","post-fx"]"#));
        assert_eq!(MeterTaps::from_value(&value), Some(taps));

        assert_eq!(MeterTaps::from_value(&value_from_json("4").unwrap()), None);
        assert_eq!(
            MeterTaps::from_value(&value_from_json(r#"["sideways"]"#).unwrap()),
            None
        );
        assert_eq!(
            MeterTaps::from_value(&value_from_json("[]").unwrap()),
            Some(MeterTaps::DEFAULT)
        );

        let mut buf = Vec::new();
        musli::storage::to_writer(&mut buf, &taps).unwrap();
        assert_eq!(musli::storage::from_slice::<MeterTaps>(&buf).unwrap(), taps);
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
        let halves = Insertion::ALL.map(|i| (i.is_post_fader(), i.has_effects()));

        for (index, half) in halves.iter().enumerate() {
            assert!(
                !halves[..index].contains(half),
                "{:?} is not distinguishable from an earlier point",
                Insertion::ALL[index]
            );
        }
    }

    /// **A lane fits a channel mismatch unless told not to**, and a missing,
    /// future or corrupt stored value reads as that same default.
    #[test]
    fn a_fold_defaults_to_fitting_and_only_an_explicit_refusal_refuses() {
        use crate::Fold;

        assert_eq!(Fold::default(), Fold::Natural);
        for fold in [Fold::Refuse, Fold::Natural] {
            assert_eq!(Fold::from_stored(fold.to_stored()), fold);
        }
        for stored in [-1, 2, i64::MAX] {
            assert_eq!(Fold::from_stored(stored), Fold::default(), "{stored}");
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
        assert_eq!(
            Insertion::Unknown.tap_index(),
            Insertion::PostFader.tap_index()
        );
        assert_eq!(Insertion::Unknown.to_chain(), Insertion::PostFader);
        assert_eq!(Insertion::Unknown.label(), Insertion::PostFader.label());
        assert_eq!(
            Insertion::from_tap_index(Insertion::Unknown.tap_index()).label(),
            Insertion::Unknown.label()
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

    /// **The narrowing for a strip with chains around its fader keeps the tap
    /// it is given.** It exists to take the never-written sentinel out of a
    /// value on its way into storage, and a narrowing that also folded the two
    /// FX points onto the plain ones would be throwing away a choice the strip
    /// offers rather than a value it cannot mean.
    #[test]
    fn narrowing_to_a_tap_keeps_every_point_but_the_sentinel() {
        for insertion in Insertion::ALL {
            assert_eq!(insertion.to_tap(), insertion);
        }

        assert_eq!(Insertion::Unknown.to_tap(), Insertion::PostFader);

        for insertion in Insertion::ALL.into_iter().chain([Insertion::Unknown]) {
            assert!(Insertion::ALL.contains(&insertion.to_tap()));
        }
    }

    /// **Narrowing a layout keeps every one a picker offers.** Like the tap
    /// narrowings it exists only to take the never-written sentinel out of a
    /// value on its way into storage, so `None` in particular has to survive:
    /// it is a layout a port or a bus is deliberately set to, not an absence.
    #[test]
    fn narrowing_a_layout_keeps_every_one_but_the_sentinel() {
        for kind in [Kind::Mono, Kind::Stereo, Kind::None] {
            assert_eq!(kind.to_layout(), kind);
        }

        assert_eq!(Kind::Unknown.to_layout(), Kind::Mono);

        for kind in [Kind::Unknown, Kind::Mono, Kind::Stereo, Kind::None] {
            assert_ne!(kind.to_layout(), Kind::Unknown);
            assert_eq!(kind.to_layout().channels(), kind.channels());
        }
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
            (BOTH, PRE, 9),
            (BOTH, POST, 9),
        ] {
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
        assert_eq!(routing(auto.resolve(2, 2), 2, 2), vec![vec![0], vec![1]]);

        let empty = auto.with(0, 0, true).with(0, 0, false);
        assert!(!empty.is_auto());
        assert!(empty.is_empty(2, 2));
        let empty_routing: Vec<Vec<usize>> = vec![vec![], vec![]];
        assert_eq!(routing(empty.resolve(2, 2), 2, 2), empty_routing);
    }

    #[test]
    fn assignments_round_trip_and_are_independent() {
        let map = ChannelMap::AUTO.with(0, 1, true).with(1, 0, true);

        assert_eq!(routing(map, 2, 2), vec![vec![1], vec![0]]);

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

        assert_eq!(peak_level(u32::MAX), PEAK_LEVELS - 1);

        for want in [1u32, 63, 64, 65, 1_000, 100_000, u32::MAX] {
            let bucket = peak_bucket(want);

            assert_eq!(bucket, PEAK_BUCKET << peak_level(want));
            assert!(bucket <= want.max(PEAK_BUCKET), "{want} got {bucket}");
        }
    }

    #[test]
    fn no_audio_is_a_layout_distinct_from_an_unwritten_one() {
        for (kind, stored, channels) in [
            (Kind::Unknown, 0, 1),
            (Kind::Mono, 1, 1),
            (Kind::Stereo, 2, 2),
            (Kind::None, 3, 0),
        ] {
            assert_eq!(kind.to_stored(), stored);
            assert_eq!(Kind::from_stored(stored), kind);
            assert_eq!(kind.channels(), channels);
            assert_eq!(kind.short().parse::<Kind>(), Ok(kind));
            assert_eq!(kind.to_string(), kind.short());

            let text = musli::json::to_string(&kind).expect("layout encodes as text");
            assert_eq!(text, format!("\"{}\"", kind.short()));
            assert_eq!(
                musli::json::from_str::<Kind>(&text).expect("layout decodes"),
                kind
            );
            let bytes = musli::descriptive::to_vec(&kind).expect("layout encodes on the wire");
            assert_eq!(
                musli::descriptive::from_slice::<Kind>(&bytes).expect("layout decodes"),
                kind
            );
        }

        assert_eq!(Kind::default(), Kind::Mono);
        for unknown in [-1, 4, i64::MAX] {
            assert_eq!(Kind::from_stored(unknown), Kind::Unknown);
            assert_eq!(Kind::from_stored(unknown).channels(), 1);
        }
    }

    #[test]
    fn audio_layout_and_midi_support_are_independent_on_the_wire() {
        for kind in [Kind::Unknown, Kind::None, Kind::Mono, Kind::Stereo] {
            for midi_enabled in [false, true] {
                let capabilities = Carries::configured(kind, midi_enabled);
                assert_eq!(capabilities.audio, kind != Kind::None);
                assert_eq!(capabilities.events, midi_enabled);
                let request = AddPortRequest {
                    direction: Direction::Input,
                    kind,
                    midi_enabled,
                };
                let text = musli::json::to_string(&request).expect("port request encodes as text");
                let back: AddPortRequest = musli::json::from_str(&text).expect("request decodes");
                assert_eq!((back.kind, back.midi_enabled), (kind, midi_enabled));
                let bytes = musli::descriptive::to_vec(&request).expect("port request encodes");
                let back: AddPortRequest =
                    musli::descriptive::from_slice(&bytes).expect("request decodes");
                assert_eq!((back.kind, back.midi_enabled), (kind, midi_enabled));

                let event = PortUpdatedEvent {
                    direction: Direction::Input,
                    port_id: PortId::new(1),
                    order: 0,
                    kind,
                    midi_enabled,
                    carries: Carries {
                        audio: false,
                        events: false,
                    },
                    controllers: Vec::new(),
                    gain: 1.0,
                    trim: 1.0,
                    output_gain: crate::DEFAULT_OUTPUT_GAIN,
                    output_delay: 0,
                    report_latency: None,
                    auto_output_delay: false,
                    polarity: Default::default(),
                    balance: 0.0,
                    mute: false,
                    solo: false,
                    analyze: false,
                    meter: MeterTaps::DEFAULT,
                    monitor: false,
                    record: false,
                };
                let text = musli::json::to_string(&event).expect("port event encodes as text");
                let back: PortUpdatedEvent = musli::json::from_str(&text).expect("event decodes");
                assert_eq!((back.kind, back.midi_enabled), (kind, midi_enabled));
                assert!(
                    back.carries.is_empty(),
                    "capability is independent of activity"
                );
                let bytes = musli::descriptive::to_vec(&event).expect("port event encodes");
                let back: PortUpdatedEvent =
                    musli::descriptive::from_slice(&bytes).expect("event decodes");
                assert_eq!((back.kind, back.midi_enabled), (kind, midi_enabled));
                assert!(back.carries.is_empty());
            }
        }

        let request: AddPortRequest =
            musli::json::from_str(r#"{"direction":"in","kind":"stereo"}"#)
                .expect("an omitted MIDI setting defaults");
        assert!(!request.midi_enabled);
        assert_eq!(request.kind, Kind::Stereo);
    }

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

    #[test]
    fn a_transport_endpoint_carries_its_format() {
        assert_eq!(Carries::default(), Carries::of(Signal::Audio));

        assert_eq!(
            Carries::of(Signal::Audio),
            Carries {
                audio: true,
                events: false,
            }
        );

        assert_eq!(
            Carries::of(Signal::Midi),
            Carries {
                audio: false,
                events: true,
            }
        );

        assert!(
            !Carries::of(Signal::Midi).is_empty(),
            "a strip is made as something"
        );

        assert!(
            Carries::of(Signal::Audio).audio && !Carries::of(Signal::Audio).events,
            "the seed says one kind and never both"
        );

        assert!(
            Carries {
                audio: false,
                events: false,
            }
            .is_empty()
        );
    }

    #[test]
    fn recording_history_details_survive_descriptive_wire() {
        let response = RecordingHistoryResponse {
            entries: vec![
                RecordingHistoryEntry {
                    at: 1,
                    action: RecordingHistoryAction::Checked,
                    outcome: RecordingHistoryOutcome::Failed,
                    detail: Some(RecordingHistoryDetail::Check {
                        issues: vec![FileIssue::FrameCount {
                            recorded_frames: 12,
                            actual_frames: 9,
                        }],
                    }),
                },
                RecordingHistoryEntry {
                    at: 2,
                    action: RecordingHistoryAction::Repaired,
                    outcome: RecordingHistoryOutcome::Succeeded,
                    detail: Some(RecordingHistoryDetail::Repair {
                        file: FileOutcome::Rewritten,
                        waveform: WaveformOutcome::Rebuilt,
                        accepted_loss_bytes: None,
                    }),
                },
            ],
        };
        let bytes = musli::descriptive::to_vec(&response).expect("history encodes");
        let back: RecordingHistoryResponse =
            musli::descriptive::from_slice(&bytes).expect("history decodes");
        assert_eq!(back.entries, response.entries);
    }

    #[test]
    #[allow(
        clippy::needless_borrows_for_generic_args,
        reason = "decoding through `&mut cursor` advances it past the payload, which the test asserts; passing the slice by value would copy it"
    )]
    fn a_json_cursor_decodes_a_tagged_sample_target() {
        let expected = SampleTarget::Port { id: PortId::new(7) };
        let next = SampleTarget::Bus { id: BusId::new(8) };
        let mut bytes = musli::json::to_vec(&expected).expect("sample target encodes as JSON");
        let boundary = bytes.len();
        bytes.extend(musli::json::to_vec(&next).expect("next sample target encodes as JSON"));
        let mut cursor = bytes.as_slice();
        let actual: SampleTarget =
            musli::json::decode(&mut cursor).expect("sample target decodes from a JSON cursor");

        assert_eq!(actual, expected);
        assert_eq!(
            cursor,
            &bytes[boundary..],
            "sample target kept the next payload"
        );
        let actual: SampleTarget = musli::json::decode(&mut cursor)
            .expect("next sample target decodes from a JSON cursor");
        assert_eq!(actual, next);
        assert!(
            cursor.is_empty(),
            "sample targets consumed both JSON payloads"
        );
    }

    #[test]
    #[allow(
        clippy::needless_borrows_for_generic_args,
        reason = "decoding through `&mut cursor` advances it past the payload, which the test asserts; passing the slice by value would copy it"
    )]
    fn a_json_cursor_decodes_a_tagged_realtime_state() {
        let expected = Realtime::Rtkit;
        let next = Realtime::Normal;
        let mut bytes = musli::json::to_vec(&expected).expect("realtime state encodes as JSON");
        let boundary = bytes.len();
        bytes.extend(musli::json::to_vec(&next).expect("next realtime state encodes as JSON"));
        let mut cursor = bytes.as_slice();
        let actual: Realtime =
            musli::json::decode(&mut cursor).expect("realtime state decodes from a JSON cursor");

        assert_eq!(actual, expected);
        assert_eq!(
            cursor,
            &bytes[boundary..],
            "realtime state kept the next payload"
        );
        let actual: Realtime = musli::json::decode(&mut cursor)
            .expect("next realtime state decodes from a JSON cursor");
        assert_eq!(actual, next);
        assert!(
            cursor.is_empty(),
            "realtime states consumed both JSON payloads"
        );
    }
}
