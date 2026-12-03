//! The settings window: everything about livemix that is a setting rather than
//! a mix.

use std::mem;
use std::rc::Rc;

use api::{Direction, GraphConfig, Insertion, SoloConfig};
use musli::{Decode, Encode};

use sockel::{Align, ClusterProps, Gap, Justify, stack};
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::class;
use crate::ctx::link_ctx;
/// The port livemix offers to take datagrams on when somebody turns them on.
const DATAGRAM_PORT: u16 = 8141;

/// The depths the page offers, which is not every number it could hold.
const JITTER_DEPTHS: [u32; 4] = [0, 2, 4, 8];

use crate::Global;
use crate::components::ballistics::{Attack, PeakHold, Release};
use crate::components::clock::{BufferSizes, frames, hz, latency_ms, limits};
use crate::components::folders::{folder_leaf, parent_folder};
use crate::components::meter::{Headroom, MeterConfig, Silence};
use crate::components::mix_view::MixView;
use crate::components::{
    AddressMenu, AnalyzerConfig, AnalyzerRange, AnalyzerScheme, AnalyzerSettings, Banner, BarHost,
    Choice, Confirm, EntityTable, ExportDesk, Face, ImportDesk, LatencyList, LayoutEditor, Note,
    Number, NumberField, PageMenu, RelatedItem, RelatedToolbar, Select, Shortcuts, StripLayout,
    StripName, StripTarget, StripTemplate, SystrayList, TapSelect, TemplateView, TextInput, Toggle,
    form, include_current,
};

use crate::l10n::{Phrases, args};
use crate::state::GlobalAutostart;
use crate::state::Listener;
use crate::theme::{Theme, ThemeConfig};
use crate::toolbar::{ToolbarConfig, ToolbarItem};
use crate::ui::{ContextMenu, Help, ManualHelp, MenuRow, OpenWindows, SizeWatch, WindowKind};

/// Which page of the settings window is showing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) enum SettingsTab {
    #[default]
    Meters,
    Analyzer,
    Audio,
    Latency,
    Solo,
    Startup,
    Server,
    Tracks,
    Appearance,
    Strips,
    Network,
    Systray,
    Shortcuts,
}

impl SettingsTab {
    const ALL: [Self; 13] = [
        Self::Meters,
        Self::Analyzer,
        Self::Solo,
        Self::Audio,
        Self::Latency,
        Self::Tracks,
        Self::Server,
        Self::Network,
        Self::Startup,
        Self::Systray,
        Self::Appearance,
        Self::Strips,
        Self::Shortcuts,
    ];

    /// The message this page is named by. A key rather than the name itself:
    /// it is read off a tab in whatever language the surface is in.
    fn label(self) -> &'static str {
        match self {
            Self::Meters => "meters-title",
            Self::Analyzer => "analyzer-title",
            Self::Solo => "solo-title",
            Self::Audio => "audio-title",
            Self::Latency => "latency-title",
            Self::Startup => "startup-title",
            Self::Server => "server-title",
            Self::Network => "network-title",
            Self::Tracks => "tracks-title",
            Self::Appearance => "appearance-title",
            Self::Strips => "strip-templates-title",
            Self::Systray => "systray-title",
            Self::Shortcuts => "shortcuts-title",
        }
    }

    /// What a browser test presses this tab by.
    fn test_name(self) -> &'static str {
        match self {
            Self::Meters => "meters",
            Self::Analyzer => "analyzer",
            Self::Solo => "solo",
            Self::Audio => "audio",
            Self::Latency => "latency",
            Self::Startup => "startup",
            Self::Server => "server",
            Self::Network => "network",
            Self::Tracks => "tracks",
            Self::Appearance => "appearance",
            Self::Strips => "strip-templates",
            Self::Systray => "systray",
            Self::Shortcuts => "shortcuts",
        }
    }

    /// The same icon the page's subject wears elsewhere, so a tab is
    /// recognizable from whatever led here.
    fn icon(self) -> &'static str {
        match self {
            Self::Meters => "adjustments-vertical",
            Self::Analyzer => "chart-bar",
            Self::Solo => "speaker-wave",
            Self::Audio => "cpu-chip",
            Self::Latency => "clock",
            Self::Startup => "power",
            Self::Server => "globe-alt",
            Self::Network => "link",
            Self::Tracks => "film",
            Self::Appearance => "swatch",
            Self::Strips => "view-columns",
            Self::Systray => "computer-desktop",
            Self::Shortcuts => "cursor-arrow-rays",
        }
    }
}

/// How wide the window has to get before the page list stands open down the
/// side instead of folding into one button. Under this the two would share a
/// width that leaves neither readable.
const STANDING_ABOVE: f64 = 40.0 * 16.0;

/// What the standing list takes out of the window, gap included, so that the
/// form is measured by what is actually left for it. See `_settings.scss`.
const STANDING_WIDTH: f64 = 15.0 * 16.0;

pub(crate) enum Msg {
    Changed,
    SetL10n(Phrases),
    SetOpenWindows(OpenWindows),
    SetMixView(MixView),
    SetTheme(Theme),
    SetTemplateView(TemplateView),
    AddTemplate,
    OpenTemplate(Option<api::StripTemplateId>),
    SetTemplateName(api::StripTemplateId, String),
    SetTemplateLayout(api::StripTemplateId, StripLayout),
    ArmRemoveTemplate(Option<api::StripTemplateId>),
    RemoveTemplate(api::StripTemplateId),
    SetToolbarItem(ToolbarItem, bool),
    SetWidth(f64),
    Pick(SettingsTab),
    SetDatagrams(bool),
    SetDatagramHost(String),
    DatagramHostMenu(bool),
    SetDatagramPort(u16),
    SetJitter(u32),
    SetPeerDraft(PeerField, String),
    AddingPeer(bool),
    ArmRemovePeer(Option<api::PeerId>),
    AddPeer,
    RemovePeer(api::PeerId),
    CopyPeerKey,
    SetSolo(Insertion),
    SetSoloExclusive(bool),
    SetSoloLevel(i32),
    SetSoloSum(bool),
    SetSoloDuck(i32),
    SetAttack(Attack),
    SetRelease(Release),
    SetPeak(PeakHold),
    SetHeadroom(Headroom),
    SetSilence(Silence),
    SetAnalyzerRange(AnalyzerRange),
    SetAnalyzerScheme(AnalyzerScheme),
    ToggleSizes(bool),
    SetQuantum(Option<u32>),
    PickDevice(String),
    ToggleDeviceSizes(bool),
    SetDevicePeriod(Option<u32>),
    SetRate(Option<u32>),
    SetEnforce(bool),
    SetRealtime(Option<bool>),
    SetLatencyCompensation(Option<bool>),
    SetAsyncOutputs(bool),
    SetBackend(Option<api::AudioBackendKind>),
    Force,
    SetVirtualInstrument(bool),
    SetAutostart(bool),
    SetHost(String),
    HostMenu(bool),
    SetPort(Option<u16>),
    ClearBind,
    SetTracksDirectory(String),
    BrowseTracksDirectory(bool),
    SetPeaksDirectory(String),
    BrowsePeaksDirectory(bool),
    SetZoomFocus(api::ZoomFocus),
    SetTakeFormat(api::TakeFormat),
    SetReturnOnStop(bool),
    ApplyRestart,
    SetSatellite(bool),
    SetHttpApi(bool),
    OpenLogs,
    FileMenu(bool),
    ResetLayout,
    ExportDesk(bool),
    ChooseDesk,
    DeskPicked,
    DeskRead(Option<String>),
    CloseDesk,
}

/// Which desk file dialog is open over the settings.
enum DeskDialog {
    Export,
    /// A chosen file, read. Each file read is counted, so choosing another
    /// starts its dialog afresh rather than keeping the last one's switches.
    Import {
        text: Option<AttrValue>,
        read: u32,
    },
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) tab: SettingsTab,
    #[prop_or_default]
    pub(crate) device: Option<Rc<str>>,
    pub(crate) meters: MeterConfig,
    pub(crate) analyzer: AnalyzerConfig,
    pub(crate) graph: GraphConfig,
    pub(crate) solo: SoloConfig,
    pub(crate) server: api::ServerConfig,
    pub(crate) tracks: api::TracksConfig,
    pub(crate) theme: ThemeConfig,
    pub(crate) toolbar: ToolbarConfig,
    pub(crate) ontab: Callback<SettingsTab>,
    pub(crate) onresetlayout: Callback<()>,
    /// The place the window's chrome leaves for this page's menus, inside the
    /// one band it draws above the page. Held by the window manager, which
    /// alone owns that band. Empty where this page is not standing in a
    /// window, and the row then draws a band of its own.
    #[prop_or_default]
    pub(crate) menus: BarHost,
}

pub(crate) struct Settings {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    _clock: Listener<()>,
    _autostart: Listener<()>,
    _server: Listener<()>,
    /// The folders in use are read off the transport.
    _transport: Listener<()>,
    _peers: Listener<()>,
    _ports: Listener<crate::state::Change<api::PortId>>,
    _graph: Listener<()>,
    _config: Listener<crate::state::Change<api::ConfigKey>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    windows: OpenWindows,
    _windows_handle: Option<ContextHandle<OpenWindows>>,
    view: MixView,
    _view_handle: Option<ContextHandle<MixView>>,
    sizes_open: bool,
    sizes_anchor: NodeRef,
    /// Whether the recordings folder is being picked.
    browsing_tracks: bool,
    /// Whether the waveforms folder is being picked.
    browsing_peaks: bool,
    device: String,
    device_sizes_open: bool,
    device_sizes_anchor: NodeRef,
    root: NodeRef,
    size: SizeWatch,
    narrow: bool,
    standing: bool,
    file_menu: bool,
    file_anchor: NodeRef,
    host_menu: bool,
    host_anchor: NodeRef,
    datagram_host_menu: bool,
    datagram_host_anchor: NodeRef,
    datagram_port: Option<u16>,
    restarting: Option<Restarting>,
    peer_draft: PeerDraft,
    peer_adding: bool,
    confirm_peer: Option<api::PeerId>,
    peer_anchor: NodeRef,
    templates: TemplateView,
    _templates_handle: Option<ContextHandle<TemplateView>>,
    template_open: Option<api::StripTemplateId>,
    confirm_template: Option<api::StripTemplateId>,
    template_anchor: NodeRef,
    desk_input: NodeRef,
    desk_dialog: Option<DeskDialog>,
    desk_reads: u32,
}

/// Which of the three fields under the peer list moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PeerField {
    Address,
    Key,
    Name,
}

/// What is in the fields under the peer list, before Add is pressed.
#[derive(Default, PartialEq, Eq)]
struct PeerDraft {
    address: String,
    key: String,
    name: String,
}

impl PeerDraft {
    /// What would be stored, or `None` while it is not yet a peer.
    fn peer(&self) -> Option<api::Peer> {
        let address = self.address.trim().parse().ok()?;
        let key = self.key.trim();

        if key.is_empty() {
            return None;
        }

        Some(api::Peer {
            address,
            key: key.to_owned(),
            name: Some(self.name.trim())
                .filter(|name| !name.is_empty())
                .map(str::to_owned),
        })
    }
}

impl Component for Settings {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let _clock = global.on_clock(ctx.link().callback(|()| Msg::Changed));
        let _autostart = global.on_autostart(ctx.link().callback(|()| Msg::Changed));
        let _server = global.on_server(ctx.link().callback(|()| Msg::Changed));
        let _transport = global.on_transport(ctx.link().callback(|()| Msg::Changed));
        let _peers = global.on_peers(ctx.link().callback(|()| Msg::Changed));
        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        let _graph = global.on_graph(ctx.link().callback(|()| Msg::Changed));
        let _config = global.on_config(ctx.link().callback(|_| Msg::Changed));

        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let (windows, _windows_handle) =
            link_ctx(ctx.link(), ctx.link().callback(Msg::SetOpenWindows));

        let (view, _view_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetMixView));

        let (templates, _templates_handle) =
            link_ctx(ctx.link(), ctx.link().callback(Msg::SetTemplateView));

        Self {
            global,
            _global_handle,
            _clock,
            _autostart,
            _server,
            _transport,
            _peers,
            _ports,
            _graph,
            _config,
            l10n,
            _l10n_handle,
            windows,
            _windows_handle,
            view,
            _view_handle,
            sizes_open: false,
            sizes_anchor: NodeRef::default(),
            browsing_tracks: false,
            browsing_peaks: false,
            device: ctx.props().device.as_deref().unwrap_or_default().to_owned(),
            device_sizes_open: false,
            device_sizes_anchor: NodeRef::default(),
            root: NodeRef::default(),
            size: SizeWatch::new(),
            narrow: false,
            standing: false,
            file_menu: false,
            file_anchor: NodeRef::default(),
            host_menu: false,
            host_anchor: NodeRef::default(),
            datagram_host_menu: false,
            datagram_host_anchor: NodeRef::default(),
            datagram_port: None,
            restarting: None,
            peer_draft: PeerDraft::default(),
            peer_adding: false,
            confirm_peer: None,
            templates,
            _templates_handle,
            template_open: None,
            confirm_template: None,
            template_anchor: NodeRef::default(),
            peer_anchor: NodeRef::default(),
            desk_input: NodeRef::default(),
            desk_dialog: None,
            desk_reads: 0,
        }
    }

    /// **A press that named a device is adopted; a press that named none is
    /// not.** The aim outlives the press that made it (the window manager keeps
    /// it so the two cannot disagree), so it arrives again on every later
    /// render — and adopting it each time would drag the picker back to that
    /// endpoint every time anything else on the page moved. What is compared is
    /// therefore the *change*, exactly as the inspector compares its `reveal`.
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if ctx.props().device != old.device
            && let Some(device) = ctx.props().device.as_deref()
        {
            self.device = device.to_owned();

            self.device_sizes_open = false;
        }

        true
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        self.size
            .measure(&self.root, ctx.link().callback(Msg::SetWidth));
    }

    fn destroy(&mut self, _: &Context<Self>) {
        self.size.disconnect();
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        let props = ctx.props();

        match msg {
            Msg::Changed => true,
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::SetOpenWindows(windows) => {
                self.windows = windows;
                false
            }
            Msg::SetMixView(view) => {
                self.view = view;
                true
            }
            Msg::SetTheme(theme) => self.store_theme(ctx, ThemeConfig { theme }),
            Msg::SetTemplateView(templates) => {
                self.templates = templates;
                true
            }
            Msg::AddTemplate => {
                let templates = self.templates.templates();
                let id = templates.new_id();

                self.templates
                    .set(templates.with(id, StripTemplate::default()));

                self.template_open = Some(id);
                true
            }
            Msg::OpenTemplate(id) => {
                self.template_open = id;
                true
            }
            Msg::SetTemplateName(id, name) => {
                let templates = self.templates.templates();

                let Some(template) = templates.get(id) else {
                    return false;
                };

                self.templates
                    .set(templates.with(id, template.with_name(name)));
                false
            }
            Msg::SetTemplateLayout(id, layout) => {
                let templates = self.templates.templates();

                let Some(template) = templates.get(id) else {
                    return false;
                };

                self.templates
                    .set(templates.with(id, template.with_layout(layout)));

                false
            }
            Msg::ArmRemoveTemplate(id) => {
                self.confirm_template = id;
                true
            }
            Msg::RemoveTemplate(id) => {
                self.templates.set(self.templates.templates().without(id));
                self.confirm_template = None;

                if self.template_open == Some(id) {
                    self.template_open = None;
                }

                true
            }
            Msg::SetToolbarItem(item, shown) => {
                self.store_toolbar(ctx, props.toolbar.showing(item, shown))
            }
            Msg::SetWidth(width) => {
                let standing = width >= STANDING_ABOVE;

                let left = if standing {
                    width - STANDING_WIDTH
                } else {
                    width
                };

                let narrow = left < form::NARROW_BELOW;

                if self.narrow == narrow && self.standing == standing {
                    return false;
                }

                self.narrow = narrow;
                self.standing = standing;
                true
            }
            Msg::Pick(tab) => {
                props.ontab.emit(tab);
                false
            }
            Msg::SetSolo(insertion) => self.store_solo(
                ctx,
                SoloConfig {
                    insertion,
                    ..props.solo
                },
            ),
            Msg::SetSoloExclusive(exclusive) => self.store_solo(
                ctx,
                SoloConfig {
                    exclusive,
                    ..props.solo
                },
            ),
            Msg::SetSoloLevel(db) => self.store_solo(
                ctx,
                SoloConfig {
                    level_db: (db as f32).clamp(SoloConfig::MIN_LEVEL_DB, SoloConfig::MAX_LEVEL_DB),
                    ..props.solo
                },
            ),
            Msg::SetSoloSum(sum) => self.store_solo(ctx, SoloConfig { sum, ..props.solo }),
            Msg::SetSoloDuck(db) => self.store_solo(
                ctx,
                SoloConfig {
                    duck_db: (db as f32).clamp(SoloConfig::MIN_DUCK_DB, SoloConfig::MAX_DUCK_DB),
                    ..props.solo
                },
            ),
            Msg::SetAttack(attack) => self.store_meters(
                ctx,
                MeterConfig {
                    attack,
                    ..props.meters
                },
            ),
            Msg::SetRelease(release) => self.store_meters(
                ctx,
                MeterConfig {
                    release,
                    ..props.meters
                },
            ),
            Msg::SetPeak(peak) => self.store_meters(
                ctx,
                MeterConfig {
                    peak,
                    ..props.meters
                },
            ),
            Msg::SetHeadroom(headroom) => self.store_meters(
                ctx,
                MeterConfig {
                    headroom,
                    ..props.meters
                },
            ),
            Msg::SetSilence(silence) => self.store_meters(
                ctx,
                MeterConfig {
                    silence,
                    ..props.meters
                },
            ),
            Msg::SetAnalyzerRange(range) => self.store_analyzer(
                ctx,
                AnalyzerConfig {
                    range,
                    ..props.analyzer
                },
            ),
            Msg::SetAnalyzerScheme(scheme) => self.store_analyzer(
                ctx,
                AnalyzerConfig {
                    scheme,
                    ..props.analyzer
                },
            ),
            Msg::ToggleSizes(open) => {
                if self.sizes_open == open {
                    return false;
                }

                self.sizes_open = open;
                true
            }
            Msg::SetQuantum(quantum) => {
                let redraw = mem::take(&mut self.sizes_open);
                self.store_graph(
                    ctx,
                    GraphConfig {
                        quantum,
                        ..props.graph
                    },
                );
                redraw
            }
            Msg::PickDevice(device) => {
                if self.device == device {
                    return false;
                }

                self.device = device;

                self.device_sizes_open = false;
                true
            }
            Msg::ToggleDeviceSizes(open) => {
                if self.device_sizes_open == open {
                    return false;
                }

                self.device_sizes_open = open;
                true
            }
            Msg::SetDevicePeriod(period) => {
                let redraw = mem::take(&mut self.device_sizes_open);

                if self.device.is_empty() {
                    return redraw;
                }

                let mut periods = self.device_periods();
                periods.set(&self.device, period);

                if let Some(payload) = periods.encode() {
                    self.global.set_config(
                        api::DevicePeriods::KEY,
                        payload,
                        api::DevicePeriods::SCOPE,
                    );
                }

                true
            }
            Msg::SetRate(rate) => self.store_graph(
                ctx,
                GraphConfig {
                    rate,
                    ..props.graph
                },
            ),
            Msg::SetEnforce(enforce) => self.store_graph(
                ctx,
                GraphConfig {
                    enforce,
                    ..props.graph
                },
            ),
            Msg::SetRealtime(realtime) => self.store_graph(
                ctx,
                GraphConfig {
                    realtime,
                    ..props.graph
                },
            ),
            Msg::SetLatencyCompensation(latency_compensation) => self.store_graph(
                ctx,
                GraphConfig {
                    latency_compensation,
                    ..props.graph
                },
            ),
            Msg::SetAsyncOutputs(async_outputs) => self.store_graph(
                ctx,
                GraphConfig {
                    async_outputs,
                    ..props.graph
                },
            ),
            Msg::SetBackend(backend) => self.store_graph(
                ctx,
                GraphConfig {
                    backend,
                    ..props.graph
                },
            ),
            Msg::Force => {
                let graph = props.graph;
                self.global.force_clock(graph.quantum, graph.rate);
                false
            }
            Msg::SetVirtualInstrument(enabled) => {
                if self.global.virtual_instrument() == enabled {
                    return false;
                }

                self.global.set_virtual_instrument(enabled);
                false
            }
            Msg::SetAutostart(enabled) => {
                if self.autostart().enabled == enabled {
                    return false;
                }

                self.global.set_autostart(enabled);
                false
            }
            Msg::SetHost(host) => {
                if host.is_empty() {
                    return false;
                }

                self.store_bind(ctx, |bind| bind.host = host);
                true
            }
            Msg::HostMenu(open) => {
                if self.host_menu == open {
                    return false;
                }

                self.host_menu = open;
                true
            }
            Msg::SetPort(port) => {
                self.store_bind(ctx, |bind| bind.port = port.unwrap_or(api::Bind::RANDOM));
                false
            }
            Msg::BrowseTracksDirectory(browsing) => {
                if self.browsing_tracks == browsing {
                    return false;
                }

                self.browsing_tracks = browsing;
                true
            }
            Msg::SetTracksDirectory(directory) => {
                let directory = directory.trim();

                let next = api::TracksConfig {
                    directory: (!directory.is_empty()).then(|| std::path::PathBuf::from(directory)),
                    ..ctx.props().tracks.clone()
                };

                self.store_tracks(ctx, next);
                true
            }
            Msg::BrowsePeaksDirectory(browsing) => {
                if self.browsing_peaks == browsing {
                    return false;
                }

                self.browsing_peaks = browsing;
                true
            }
            Msg::SetPeaksDirectory(directory) => {
                let directory = directory.trim();

                let next = api::TracksConfig {
                    peaks_directory: (!directory.is_empty())
                        .then(|| std::path::PathBuf::from(directory)),
                    ..ctx.props().tracks.clone()
                };

                self.store_tracks(ctx, next);
                true
            }
            Msg::SetJitter(depth) => self.edit_peer_config(|mine| {
                if mine.jitter == depth {
                    return false;
                }

                mine.jitter = depth;
                true
            }),
            Msg::SetDatagrams(on) => {
                let fallback = self.datagram_port.unwrap_or(DATAGRAM_PORT);
                let mut previous = None;

                let changed = self.edit_peer_config(|mine| {
                    previous = mine.datagrams;

                    let wanted = on.then_some(fallback);

                    if mine.datagrams == wanted {
                        return false;
                    }

                    mine.datagrams = wanted;
                    true
                });

                if let Some(port) = previous {
                    self.datagram_port = Some(port);
                }

                changed
            }
            Msg::SetDatagramHost(host) => {
                let wanted = (!host.is_empty()).then_some(host);

                self.edit_peer_config(|mine| {
                    if mine.datagram_host == wanted {
                        return false;
                    }

                    mine.datagram_host = wanted;
                    true
                })
            }
            Msg::DatagramHostMenu(open) => {
                if self.datagram_host_menu == open {
                    return false;
                }

                self.datagram_host_menu = open;
                true
            }
            Msg::SetDatagramPort(port) => self.edit_peer_config(|mine| {
                if mine.datagrams.is_none() || mine.datagrams == Some(port) {
                    return false;
                }

                mine.datagrams = Some(port);
                true
            }),
            Msg::SetPeerDraft(field, value) => {
                let draft = &mut self.peer_draft;

                match field {
                    PeerField::Address => draft.address = value,
                    PeerField::Key => draft.key = value,
                    PeerField::Name => draft.name = value,
                }

                true
            }
            Msg::AddPeer => {
                let Some(peer) = self.peer_draft.peer() else {
                    return false;
                };

                if let Some(payload) = peer.encode() {
                    self.global.set_config(
                        api::Peer::key_of(api::PeerId::new(crate::ui::random_u64())),
                        payload,
                        api::Peer::SCOPE,
                    );
                }

                self.peer_draft = PeerDraft::default();
                self.peer_adding = false;
                true
            }
            Msg::AddingPeer(adding) => {
                self.peer_adding = adding;

                if !adding {
                    self.peer_draft = PeerDraft::default();
                }

                true
            }
            Msg::ArmRemovePeer(armed) => {
                self.confirm_peer = armed;
                true
            }
            Msg::RemovePeer(id) => {
                self.confirm_peer = None;
                self.global
                    .remove_config(api::Peer::key_of(id), api::Peer::SCOPE);
                true
            }
            Msg::CopyPeerKey => {
                let key = self
                    .global
                    .configs()
                    .borrow()
                    .get(&api::PeerConfig::KEY)
                    .and_then(api::PeerConfig::decode)
                    .and_then(|config| config.key);

                if let Some(key) = key {
                    crate::ui::copy(&key);
                }

                false
            }
            Msg::SetZoomFocus(zoom_focus) => {
                let next = api::TracksConfig {
                    zoom_focus,
                    ..ctx.props().tracks.clone()
                };

                self.store_tracks(ctx, next);
                true
            }
            Msg::SetTakeFormat(take_format) => {
                let next = api::TracksConfig {
                    take_format,
                    ..ctx.props().tracks.clone()
                };

                self.store_tracks(ctx, next);
                true
            }
            Msg::SetReturnOnStop(return_on_stop) => {
                let next = api::TracksConfig {
                    return_on_stop,
                    ..ctx.props().tracks.clone()
                };

                self.store_tracks(ctx, next);
                true
            }
            Msg::SetSatellite(satellite) => {
                if ctx.props().server.satellite == satellite {
                    return false;
                }

                self.store_server(
                    ctx,
                    api::ServerConfig {
                        satellite,
                        ..ctx.props().server.clone()
                    },
                );

                true
            }
            Msg::SetHttpApi(http_api) => {
                if ctx.props().server.http_api == http_api {
                    return false;
                }

                self.store_server(
                    ctx,
                    api::ServerConfig {
                        http_api,
                        ..ctx.props().server.clone()
                    },
                );

                true
            }
            Msg::ClearBind => {
                self.host_menu = false;
                self.store_server(
                    ctx,
                    api::ServerConfig {
                        bind: None,
                        ..ctx.props().server.clone()
                    },
                );
                true
            }
            Msg::ApplyRestart => {
                self.restarting = Some(match self.restart_origin(ctx) {
                    Some(origin) => {
                        crate::ui::follow(origin.clone());
                        Restarting::Following(origin)
                    }
                    None => Restarting::Lost,
                });

                self.global.restart();
                true
            }
            Msg::OpenLogs => {
                self.global.open_logs();
                false
            }
            Msg::FileMenu(open) => {
                self.file_menu = open;
                true
            }
            Msg::ResetLayout => {
                props.onresetlayout.emit(());
                false
            }
            Msg::ExportDesk(open) => {
                self.desk_dialog = open.then_some(DeskDialog::Export);
                true
            }
            Msg::ChooseDesk => {
                if let Some(input) = self.desk_input.cast::<HtmlInputElement>() {
                    input.set_value("");
                    input.click();
                }

                false
            }
            Msg::DeskPicked => {
                let Some(file) = self
                    .desk_input
                    .cast::<HtmlInputElement>()
                    .and_then(|input| input.files())
                    .and_then(|files| files.get(0))
                else {
                    return false;
                };

                crate::file_io::read_text(&file, ctx.link().callback(Msg::DeskRead));
                false
            }
            Msg::DeskRead(text) => {
                self.desk_reads = self.desk_reads.wrapping_add(1);
                self.desk_dialog = Some(DeskDialog::Import {
                    text: text.map(AttrValue::from),
                    read: self.desk_reads,
                });
                true
            }
            Msg::CloseDesk => {
                self.desk_dialog = None;
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let current = ctx.props().tab;
        let link = ctx.link();

        let pages = SettingsTab::ALL
            .into_iter()
            .map(|tab| {
                Choice::new(tab, self.l10n.text(tab.label()))
                    .key(tab.test_name())
                    .glyph(html! {
                        <icon name={tab.icon()} class={class::MENU_GLYPH} aria-hidden="true" />
                    })
            })
            .collect::<Vec<_>>();

        let button = {
            let label = self.l10n.text(current.label());
            let glyph = current.icon();
            let choice = current.test_name();

            Callback::from(move |face: Face| {
                html! {
                    <button
                        ref={face.anchor}
                        type="button"
                        class={classes!(class::SETTINGS_PAGE_SELECT, face.open.then_some(class::ACTIVE))}
                        aria-haspopup="menu"
                        aria-expanded={face.open.to_string()}
                        data-test="settings-tab"
                        data-choice={choice}
                        onclick={face.onclick}
                    >
                        <icon name={glyph} aria-hidden="true" />
                        <span class={classes!(class::SETTINGS_PAGE_LABEL, class::FILL)}>{label.clone()}</span>
                        <icon name="chevron-down" class={class::VALUE_SELECT_GLYPH} />
                    </button>
                }
            })
        };

        let page = match current {
            SettingsTab::Meters => self.meters_page(ctx),
            SettingsTab::Analyzer => self.analyzer_page(ctx),
            SettingsTab::Audio => self.audio_page(ctx),
            SettingsTab::Latency => self.latency_page(ctx),
            SettingsTab::Solo => self.solo_page(ctx),
            SettingsTab::Startup => self.startup_page(ctx),
            SettingsTab::Server => self.server_page(ctx),
            SettingsTab::Network => self.network_page(ctx),
            SettingsTab::Tracks => self.tracks_page(ctx),
            SettingsTab::Appearance => self.appearance_page(ctx),
            SettingsTab::Strips => self.strip_templates_page(ctx),
            SettingsTab::Systray => self.systray_page(),
            SettingsTab::Shortcuts => html! { <Shortcuts narrow={self.narrow} /> },
        };

        let mut related = vec![self.file_item(ctx)];
        related.extend(self.related());

        html! {
            <div
                class={classes!(class::SETTINGS_WINDOW, self.standing.then_some(class::STANDING))}
                ref={self.root.clone()}
            >
                <RelatedToolbar
                    label={self.l10n.text("config-related-label")}
                    host={ctx.props().menus.clone()}
                    items={related}
                />
                {self.file_menu(ctx)}
                {self.desk_dialog(ctx)}
                <input
                    ref={self.desk_input.clone()}
                    type="file"
                    class={class::OFFSCREEN}
                    accept=".json,application/json"
                    data-test="desk-import-file"
                    onchange={link.callback(|_: Event| Msg::DeskPicked)}
                />
                <div class={classes!(stack(Gap::Snug), class::SETTINGS_TABS)}>
                    <PageMenu<SettingsTab>
                        {current}
                        options={pages}
                        standing={self.standing}
                        {button}
                        test="settings-tab"
                        prompt={self.l10n.text("window-settings")}
                        onchange={link.callback(Msg::Pick)}
                    />
                </div>
                <div class={class::SETTINGS_PAGE}>{page}</div>
            </div>
        }
    }
}

impl Settings {
    /// **The one word this window's own command stands under**, in the band
    /// its chrome leaves above the page.
    fn file_item(&self, ctx: &Context<Self>) -> RelatedItem {
        RelatedItem {
            test: "settings-file",
            icon: "document",
            tooltip: self.l10n.text("settings-file-hint").into(),
            label: Some(self.l10n.text("settings-file").into()),
            opens: true,
            node_ref: self.file_anchor.clone(),
            onpress: ctx.link().callback(|_: MouseEvent| Msg::FileMenu(true)),
            ..Default::default()
        }
    }

    /// The desk as a file, out and in, and resetting the arrangement: commands
    /// about the whole desk rather than about anything one page stores.
    ///
    /// Reset closes every window and puts the docks back. On a page it read as
    /// one more setting, and it was the only press there that nothing on the
    /// page could undo.
    fn file_menu(&self, ctx: &Context<Self>) -> Html {
        if !self.file_menu {
            return Html::default();
        }

        let link = ctx.link();

        html! {
            <ContextMenu
                icon="document"
                prompt={self.l10n.text("settings-file")}
                anchor={self.file_anchor.clone()}
                on_close={link.callback(|()| Msg::FileMenu(false))}
            >
                <menu-group>
                    {MenuRow::new(
                        "settings-desk-export",
                        "arrow-up-tray",
                        self.l10n.text("desk-export-hint"),
                        self.l10n.text("desk-export"),
                        link.batch_callback(|_: MouseEvent| {
                            vec![Msg::FileMenu(false), Msg::ExportDesk(true)]
                        }),
                    ).render()}
                    {MenuRow::new(
                        "settings-desk-import",
                        "arrow-down-tray",
                        self.l10n.text("desk-import-hint"),
                        self.l10n.text("desk-import"),
                        link.batch_callback(|_: MouseEvent| {
                            vec![Msg::FileMenu(false), Msg::ChooseDesk]
                        }),
                    ).render()}
                    <separator />
                    {MenuRow::new(
                        "layout-reset",
                        "arrow-path",
                        self.l10n.text("layout-reset-hint"),
                        self.l10n.text("layout-reset"),
                        link.batch_callback(|_: MouseEvent| {
                            vec![Msg::FileMenu(false), Msg::ResetLayout]
                        }),
                    ).danger().render()}
                </menu-group>
            </ContextMenu>
        }
    }

    /// The dialog exporting the desk, or importing a file into it, where one
    /// is open.
    fn desk_dialog(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let on_close = link.callback(|()| Msg::CloseDesk);

        match &self.desk_dialog {
            None => Html::default(),
            Some(DeskDialog::Export) => html! { <ExportDesk {on_close} /> },
            Some(DeskDialog::Import { text, read }) => html! {
                <ImportDesk
                    key={*read}
                    text={text.clone()}
                    on_again={link.callback(|()| Msg::ChooseDesk)}
                    {on_close}
                />
            },
        }
    }

    /// The one destination the desk's settings offer: what is actually
    /// stored, whichever page happens to be open. Kept as a single-square
    /// toolbar, matching the run [`Config`](crate::components::Config) draws
    /// for every other target, rather than a bare button standing alone.
    fn related(&self) -> Vec<RelatedItem> {
        let windows = self.windows.clone();
        let window = WindowKind::Raw(api::RawTarget::Global);

        vec![RelatedItem {
            test: "settings-related-raw",
            icon: window.icon(),
            tooltip: self.l10n.text("window-raw-open").into(),
            onpress: Callback::from(move |_: MouseEvent| windows.show(window)),
            ..Default::default()
        }]
    }

    /// A page's own form, narrowed the same way the window around it is.
    fn form_class(&self) -> Classes {
        form::class(self.narrow)
    }

    /// How every meter on the surface moves. One stored value, which every
    /// meter follows at once: that is the point of it being here rather than
    /// on each strip.
    fn meters_page(&self, ctx: &Context<Self>) -> Html {
        let config = ctx.props().meters;
        let link = ctx.link();
        let fresh = MeterConfig::default();

        html! {
            <div class={self.form_class()}>
                <span class={class::FORM_HINT}>{self.l10n.text("meters-global-hint")}</span>

                {self.chooser("meters-attack", "meters-attack-hint",
                    self.named(Attack::ALL, |value| value.label()),
                    config.attack,
                    link.callback(Msg::SetAttack),
                    link.callback(move |()| Msg::SetAttack(fresh.attack)))}

                {self.chooser("meters-release", "meters-release-hint",
                    self.named(Release::ALL, |value| value.label()),
                    config.release,
                    link.callback(Msg::SetRelease),
                    link.callback(move |()| Msg::SetRelease(fresh.release)))}

                {self.chooser("meters-peak", "meters-peak-hint",
                    self.named(PeakHold::ALL, |value| value.label()),
                    config.peak,
                    link.callback(Msg::SetPeak),
                    link.callback(move |()| Msg::SetPeak(fresh.peak)))}

                {self.chooser("meters-headroom", "meters-headroom-hint",
                    valued(Headroom::ALL, |value| value.label()),
                    config.headroom,
                    link.callback(Msg::SetHeadroom),
                    link.callback(move |()| Msg::SetHeadroom(fresh.headroom)))}

                {self.chooser("meters-silence", "meters-silence-hint",
                    valued(Silence::ALL, |value| value.label()),
                    config.silence,
                    link.callback(Msg::SetSilence),
                    link.callback(move |()| Msg::SetSilence(fresh.silence)))}
            </div>
        }
    }

    /// How every analyzer on the surface is read.
    fn analyzer_page(&self, ctx: &Context<Self>) -> Html {
        let config = ctx.props().analyzer;
        let link = ctx.link();

        html! {
            <div class={self.form_class()}>
                <Note
                    text={self.l10n.text("analyzer-global-hint")}
                    detail={self.l10n.text("analyzer-global-hint-detail")}
                />

                <AnalyzerSettings
                    analyzer={config}
                    onrange={link.callback(Msg::SetAnalyzerRange)}
                    onscheme={link.callback(Msg::SetAnalyzerScheme)}
                    attack={ctx.props().meters.attack}
                    release={ctx.props().meters.release}
                    onattack={link.callback(Msg::SetAttack)}
                    onrelease={link.callback(Msg::SetRelease)}
                />
            </div>
        }
    }

    /// How the running backend arrives at its block size.
    fn quantum_control(clock: &api::GraphClockEvent) -> api::QuantumControl {
        clock
            .backend
            .map_or(api::QuantumControl::Negotiated, |kind| {
                kind.capabilities().quantum
            })
    }

    /// One word from the running backend's vocabulary.
    fn word(&self, key: &str, shared: bool) -> AttrValue {
        match shared {
            true => self.l10n.text(key).into(),
            false => self.l10n.text(&format!("{key}-device")).into(),
        }
    }

    /// The name the buffer section goes by, which is the running backend's word
    /// for what a size *is*.
    fn section_title(control: api::QuantumControl) -> &'static str {
        match control {
            api::QuantumControl::Negotiated => "clock-title",
            api::QuantumControl::PerStream => "clock-title-device",
            api::QuantumControl::Fixed => "clock-title-fixed",
        }
    }

    /// Which stack livemix runs on, and what that stack's buffers are doing.
    fn audio_page(&self, ctx: &Context<Self>) -> Html {
        let clock = self.global.clock().borrow();
        let link = ctx.link();

        if clock.backends.is_empty() {
            return html! {
                <div class={self.form_class()}>
                    <Note
                        text={self.l10n.text("backend-unknown")}
                        detail={self.l10n.text("backend-unknown-detail")}
                    />
                </div>
            };
        }

        let wanted = clock.backend_wanted;

        let choices = clock
            .backends
            .iter()
            .map(|status| {
                let kind = status.kind;

                self.choice(
                    self.l10n.text(kind.title()),
                    wanted == Some(kind),
                    false,
                    link.callback(move |()| Msg::SetBackend(Some(kind))),
                )
            })
            .collect::<Html>();

        let mismatch = wanted
            .filter(|&kind| clock.backend != Some(kind))
            .map(|kind| {
                let availability = clock
                    .backends
                    .iter()
                    .find(|status| status.kind == kind)
                    .map(|status| &status.availability);

                let key = match availability {
                    Some(api::Availability::Absent) => "clock-backend-absent",
                    _ => "clock-backend-unavailable",
                };

                let args =
                    crate::l10n::args([("backend", self.l10n.text(kind.title()).to_string())]);

                html! {
                    <Note
                        text={self.l10n.msg(key, &args)}
                        detail={self.l10n.msg(&format!("{key}-detail"), &args)}
                    />
                }
            });

        html! {
            <div class={self.form_class()}>
                <Note
                    text={self.l10n.text("backend-hint")}
                    detail={self.l10n.text("backend-hint-detail")}
                />

                {self.setting(
                    "clock-backend",
                    "clock-backend-hint",
                    html! { <div class={classes!(class::SEGMENTED_TABLE, class::CHOICE_TABLE, self.narrow.then_some(class::NARROW))}>{choices}</div> },
                    Some(link.callback(|()| Msg::SetBackend(GraphConfig::default().backend))),
                )}

                {self.reading("clock-backend-state", match clock.backend {
                    Some(kind) => self.l10n.text(kind.title()),
                    None => self.l10n.text("clock-backend-none"),
                })}

                {mismatch}

                {self.buffers(ctx, &clock)}

                {self.realtime_setting(ctx, &clock)}

                {self.async_outputs_setting(ctx, &clock)}

                {self.virtual_instrument(ctx)}
            </div>
        }
    }

    /// The virtual instrument, which is one switch: on, the desk offers a MIDI
    /// device wherever a real one is offered; off, it is nowhere. Naming it on
    /// a channel is the person's, exactly as it is for hardware.
    fn virtual_instrument(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let on = self.global.virtual_instrument();

        html! {
            <>
                {form::heading(&self.l10n, "virtual-instrument", None)}

                <Note
                    text={self.l10n.text("virtual-instrument-hint")}
                    detail={self.l10n.text("virtual-instrument-hint-detail")}
                />

                {self.switched(
                    "virtual-instrument-enabled",
                    "virtual-instrument-enabled-hint",
                    self.switch(
                        "virtual-instrument-enabled",
                        on,
                        link.callback(Msg::SetVirtualInstrument),
                    ),
                    None,
                )}
            </>
        }
    }

    /// What the running backend's buffers are doing, and what livemix asks of
    /// them.
    fn buffers(&self, ctx: &Context<Self>, clock: &api::GraphClockEvent) -> Html {
        let config = ctx.props().graph;
        let link = ctx.link();

        let control = Self::quantum_control(clock);
        let shared_graph = control.is_shared();

        let heading = form::heading(&self.l10n, Self::section_title(control), None);

        if !control.is_settable() {
            return html! {
                <>
                    {heading}
                    <Note
                        text={self.l10n.text("clock-fixed-hint")}
                        detail={self.l10n.text("clock-fixed-hint-detail")}
                    />
                </>
            };
        }

        let readings = html! {
            <>
                {self.named_reading(self.word("clock-quantum", shared_graph),
                    frames(&self.l10n, clock.quantum, clock.rate))}
                {self.reading("clock-rate", hz(&self.l10n, clock.rate))}
                {{
                    let format = clock.format.clone().map_or_else(
                        || self.l10n.text("clock-unknown").into(),
                        AttrValue::from,
                    );

                    if shared_graph {
                        self.reading("clock-format", format)
                    } else {
                        self.closing_reading("clock-format", format)
                    }
                }}

                if shared_graph {
                    <>
                        {self.reading("clock-forced", match clock.forced_quantum {
                            Some(quantum) => frames(&self.l10n, Some(quantum), clock.rate),
                            None => self.l10n.text("clock-not-forced").into(),
                        })}
                        {self.reading("clock-forced-rate", match clock.forced_rate {
                            Some(rate) => hz(&self.l10n, Some(rate)),
                            None => self.l10n.text("clock-not-forced").into(),
                        })}
                        {self.reading("clock-default-quantum",
                            frames(&self.l10n, clock.default_quantum, clock.rate))}
                        {self.reading("clock-default-rate", hz(&self.l10n, clock.default_rate))}
                        {self.closing_reading("clock-limits", limits(&self.l10n, clock))}
                    </>
                }

                <div class={class::FORM_RULE} />
            </>
        };

        let sizes_open = self.sizes_open;

        let sizes = sizes_open.then(|| {
            html! {
                <BufferSizes
                    anchor={self.sizes_anchor.clone()}
                    quantum={config.quantum}
                    rate={clock.rate}
                    on_pick={link.callback(Msg::SetQuantum)}
                    on_close={link.callback(|()| Msg::ToggleSizes(false))}
                />
            }
        });

        let size_label = match config.quantum {
            Some(quantum) => AttrValue::from(
                self.l10n
                    .msg("clock-frames", &args([("frames", quantum.to_string())])),
            ),
            None => self.l10n.text("clock-auto").into(),
        };

        let wanted = config.quantum;

        let backend = clock
            .backend
            .map(|kind| self.l10n.text(kind.title()).to_string())
            .unwrap_or_default();

        let why = |key: &str| {
            let args = args([("backend", backend.clone())]);

            html! {
                <Note
                    text={self.l10n.msg(key, &args)}
                    detail={self.l10n.msg(&format!("{key}-detail"), &args)}
                />
            }
        };

        let (can_enforce, can_apply) =
            remedies(control, clock.writable, clock.forced_quantum == wanted);

        let enforce_why = (!can_enforce).then(|| why("clock-enforce-unavailable"));

        let apply_why = match (shared_graph, clock.writable) {
            (false, _) => Some(why("clock-apply-unavailable")),
            (true, false) => Some(html! {
                <Note
                    text={self.l10n.text("clock-unavailable")}
                    detail={self.l10n.text("clock-unavailable-detail")}
                />
            }),
            (true, true) => None,
        };

        html! {
            <>
                {heading}

                {{
                    let (key, args) = match clock.backend {
                        None => (
                            "clock-backend-pending-hint",
                            args([("backend", String::new())]),
                        ),
                        Some(kind) => (
                            if shared_graph { "clock-global-hint" } else { "clock-own-hint" },
                            args([("backend", self.l10n.text(kind.title()).to_string())]),
                        ),
                    };

                    html! {
                        <Note
                            test="clock-said"
                            text={self.l10n.msg(key, &args)}
                            detail={self.l10n.msg(&format!("{key}-detail"), &args)}
                        />
                    }
                }}

                {readings}

                {form::setting_with_mark(
                    &self.l10n,
                    "clock-wanted",
                    Some(html! { <Help text={self.wanted_hint(wanted, clock.rate, shared_graph)} /> }),
                    html! {
                        <>
                            <sockel::Button
                                class={classes!(class::VALUE_SELECT, class::FILL, class::SOFT_FIELD)}
                                icon={html! { <icon name="chevron-down" /> }}
                                trailing=true
                                spread=true
                                node_ref={self.sizes_anchor.clone()}
                                haspopup="menu"
                                expanded={sizes_open}
                                testid="clock-size"
                                onclick={link.callback(move |_: MouseEvent| Msg::ToggleSizes(!sizes_open))}
                            >
                                {size_label}
                            </sockel::Button>
                            {sizes}
                        </>
                    },
                    Some(link.callback(|()| Msg::SetQuantum(GraphConfig::default().quantum))),
                )}

                if shared_graph {
                    {self.out_of_range(wanted, clock)}
                }

                {self.rate_setting(ctx, config.rate)}
                {self.rate_refused(config.rate, clock, shared_graph)}

                {self.switched(
                    "clock-enforce",
                    "clock-enforce-hint",
                    html! {
                        <sockel::Switch
                            on={config.enforce}
                            on_change={link.callback(Msg::SetEnforce)}
                            testid="clock-enforce"
                            disabled={!can_enforce}
                        />
                    },
                    Some(link.callback(|()| Msg::SetEnforce(GraphConfig::default().enforce))),
                )}

                {enforce_why}

                <div class={class::FORM_FIELD}>
                    <sockel::Button
                        disabled={!can_apply}
                        title={self.l10n.text("clock-apply-hint")}
                        onclick={link.callback(|_: MouseEvent| Msg::Force)}
                    >
                        {self.l10n.text("clock-apply")}
                    </sockel::Button>

                    {apply_why}
                </div>

                if !shared_graph {
                    {self.device_setting(ctx, clock)}
                }
            </>
        }
    }

    /// **How long sound takes to leave each strip**, what apps are told of it,
    /// and the switch that decides whether they are told: outputs hand their
    /// devices' latency back to what plays into the desk, so a video player can
    /// hold its picture back to match.
    fn latency_page(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let on = ctx.props().graph.compensates_latency();

        html! {
            <div class={self.form_class()}>
                <Note
                    text={self.l10n.text("latency-hint")}
                    detail={self.l10n.text("latency-hint-detail")}
                />

                {self.switched(
                    "clock-latency-compensation",
                    "clock-latency-compensation-hint",
                    self.switch(
                        "clock-latency-compensation",
                        on,
                        link.callback(|on| Msg::SetLatencyCompensation(Some(on))),
                    ),
                    Some(link.callback(|()| {
                        Msg::SetLatencyCompensation(GraphConfig::default().latency_compensation)
                    })),
                )}

                <LatencyList compensates={on} />
            </div>
        }
    }

    /// **The controls the tray menu offers beside its own lines**, in the
    /// order it lists them.
    fn systray_page(&self) -> Html {
        html! {
            <div class={self.form_class()}>
                <Note
                    text={self.l10n.text("systray-hint")}
                    detail={self.l10n.text("systray-hint-detail")}
                />

                <SystrayList />
            </div>
        }
    }

    /// Whether what leaves the desk is handed on a cycle late, so a slow mix
    /// cannot make the rest of the graph late. Only PipeWire has a graph to
    /// make late.
    fn async_outputs_setting(&self, ctx: &Context<Self>, clock: &api::GraphClockEvent) -> Html {
        if clock.backend != Some(api::AudioBackendKind::PipeWire) {
            return Html::default();
        }

        let link = ctx.link();

        html! {
            <>
                <div class={class::FORM_RULE} />

                {self.switched(
                    "clock-async-outputs",
                    "clock-async-outputs-hint",
                    self.switch(
                        "clock-async-outputs",
                        ctx.props().graph.async_outputs,
                        link.callback(Msg::SetAsyncOutputs),
                    ),
                    Some(link.callback(|()| {
                        Msg::SetAsyncOutputs(GraphConfig::default().async_outputs)
                    })),
                )}
            </>
        }
    }

    /// Whether livemix's own audio thread asks to preempt the rest of the
    /// machine.
    fn realtime_setting(&self, ctx: &Context<Self>, clock: &api::GraphClockEvent) -> Html {
        if !clock.realtime_supported {
            return Html::default();
        }

        let link = ctx.link();
        let asking = clock.realtime_wanted;

        html! {
            <>
                <div class={class::FORM_RULE} />

                {self.switched(
                    "clock-realtime",
                    "clock-realtime-hint",
                    self.switch(
                        "clock-realtime",
                        asking,
                        link.callback(|on| Msg::SetRealtime(Some(on))),
                    ),
                    Some(link.callback(|()| Msg::SetRealtime(GraphConfig::default().realtime))),
                )}

                {{
                    let state = self.l10n.text(match clock.realtime {
                        api::Realtime::Normal => "clock-realtime-normal",
                        api::Realtime::Direct => "clock-realtime-direct",
                        api::Realtime::Rtkit => "clock-realtime-rtkit",
                        api::Realtime::ProAudio => "clock-realtime-pro-audio",
                        api::Realtime::Denied => "clock-realtime-denied",
                    });

                    if clock.realtime == api::Realtime::Denied {
                        self.reading("clock-realtime-state", state)
                    } else {
                        self.closing_reading("clock-realtime-state", state)
                    }
                }}

                {(clock.realtime == api::Realtime::Denied).then(|| html! {
                    <Note
                        text={self.l10n.text("clock-realtime-denied")}
                        detail={self.l10n.text("clock-realtime-denied-detail")}
                    />
                })}
            </>
        }
    }

    /// Whether livemix starts with the desktop session.
    fn startup_page(&self, ctx: &Context<Self>) -> Html {
        let autostart = self.autostart();
        let link = ctx.link();

        if !autostart.supported {
            return html! {
                <div class={class::BANNER}>
                    {self.l10n.text("startup-unsupported")}
                    <Help text={self.l10n.text("startup-unsupported-detail")} />
                </div>
            };
        }

        html! {
            <div class={self.form_class()}>
                <Note
                    text={self.l10n.text("startup-hint")}
                    detail={self.l10n.text("startup-hint-detail")}
                />

                {self.switched(
                    "startup-enabled",
                    "startup-enabled-hint",
                    self.switch(
                        "startup-enabled",
                        autostart.enabled,
                        link.callback(Msg::SetAutostart),
                    ),
                    None,
                )}
            </div>
        }
    }

    /// Where livemix listens, which is the one setting it cannot apply to
    /// itself while it runs.
    fn network_page(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let peers = self.peers();

        let mine = self
            .global
            .configs()
            .borrow()
            .get(&api::PeerConfig::KEY)
            .and_then(api::PeerConfig::decode)
            .unwrap_or_default();

        let key = mine.key.clone().unwrap_or_default();

        let own_key = self.field(
            "peers-own-key",
            "peers-own-key-hint",
            html! {
                <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, ..Default::default() }.classes(), class::FORM_READING_ROW)}>
                    <span class={class::FORM_READING} data-test="peers-own-key">{key.clone()}</span>
                    <sockel::Button
                        icon={html! { <icon name="clipboard-document" /> }}
                        testid="peers-copy-key"
                        disabled={key.is_empty()}
                        onclick={link.callback(move |_: MouseEvent| Msg::CopyPeerKey)}
                    >
                        {self.l10n.text("peers-copy-key")}
                    </sockel::Button>
                </div>
            },
        );

        let udp_on = mine.datagrams.is_some();

        let unbound = udp_on && self.global.server().borrow().datagrams.is_none();

        let datagrams = self.switched(
            "peers-udp",
            "peers-udp-hint",
            html! {
                <sockel::Switch on={udp_on} testid="peers-udp" on_change={link.callback(Msg::SetDatagrams)} />
            },
            None,
        );

        let datagram_port = {
            let showing = mine
                .datagrams
                .or(self.datagram_port)
                .unwrap_or(DATAGRAM_PORT);

            self.field(
                "peers-udp-port",
                "peers-udp-port-hint",
                html! {
                    <NumberField<u16>
                        number={Number::new(Some(showing), 1, u16::MAX).test("peers-udp-port")}
                        disabled={!udp_on}
                        on_commit={link.callback(Msg::SetDatagramPort)}
                    />
                },
            )
        };

        let datagram_host = {
            let host = mine
                .datagram_host
                .clone()
                .unwrap_or_else(|| api::Bind::ANY.to_owned());

            let menu = self.datagram_host_menu.then(|| {
                html! {
                    <AddressMenu
                        host={host.clone()}
                        addresses={self.global.server().borrow().addresses.clone()}
                        prompt={self.l10n.text("peers-udp-host")}
                        anchor={self.datagram_host_anchor.clone()}
                        test="peers-udp-host"
                        on_pick={link.callback(Msg::SetDatagramHost)}
                        on_close={link.callback(|()| Msg::DatagramHostMenu(false))}
                    />
                }
            });

            self.field(
                "peers-udp-host",
                "peers-udp-host-hint",
                html! {
                    <>
                        <sockel::Button
                            class={classes!(class::FILL, class::START)}
                            icon={html! { <icon name="globe-alt" /> }}
                            node_ref={self.datagram_host_anchor.clone()}
                            testid="peers-udp-host"
                            disabled={!udp_on}
                            onclick={link.callback(|_: MouseEvent| Msg::DatagramHostMenu(true))}
                        >
                            <span class={classes!(class::FORM_READING, class::BTN_READING)}>{host}</span>
                        </sockel::Button>
                        {menu}
                    </>
                },
            )
        };

        let jitter = {
            let depth = mine.jitter;

            let options = JITTER_DEPTHS
                .into_iter()
                .map(|which| Choice::new(which, self.depth_label(which)).key(which.to_string()))
                .collect::<Vec<_>>();

            let button = {
                let label = self.depth_label(depth);
                let disabled = !udp_on;

                Callback::from(move |face: Face| {
                    html! {
                        <sockel::Button
                            class={classes!(class::VALUE_SELECT, class::FILL, class::SOFT_FIELD)}
                            icon={html! { <icon name="chevron-down" class={class::VALUE_SELECT_GLYPH} /> }}
                            trailing=true
                            spread=true
                            node_ref={face.anchor}
                            haspopup="menu"
                            expanded={face.open}
                            testid="peers-jitter"
                            {disabled}
                            onclick={face.onclick}
                        >
                            {label.clone()}
                        </sockel::Button>
                    }
                })
            };

            self.field(
                "peers-jitter",
                "peers-jitter-hint",
                html! {
                    <Select<u32>
                        current={depth}
                        {options}
                        {button}
                        prompt={self.l10n.text("peers-jitter")}
                        help={self.l10n.text("peers-jitter-hint")}
                        onchange={link.callback(Msg::SetJitter)}
                    />
                },
            )
        };

        let states = self.global.peers().borrow();

        let rows = peers.into_iter().map(|(id, peer)| {
            let armed = self.confirm_peer == Some(id);

            let confirm = armed.then(|| {
                html! {
                    <Confirm
                        prompt={self.l10n.text("peers-remove-prompt")}
                        cost={self.l10n.text("peers-remove-cost")}
                        action={self.l10n.text("peers-remove-action")}
                        anchor={self.peer_anchor.clone()}
                        onconfirm={link.callback(move |()| Msg::RemovePeer(id))}
                        oncancel={link.callback(|()| Msg::ArmRemovePeer(None))}
                        test="peer-remove-confirm"
                    />
                }
            });

            let link_state = states.iter().find(|link| link.id == id);
            let state = link_state.map(|link| link.state).unwrap_or_default();

            let fast = link_state.is_some_and(|link| link.fast);

            let faults = link_state.map(|link| link.faults).unwrap_or_default();

            let address = peer.address.to_string();

            let (name, reading) = match &peer.name {
                Some(name) => (name.clone(), Some(address)),
                None => (address, None),
            };

            html! {
                <div class={classes!(class::ENTITY_ROW, class::JOINED_ROW)} data-test="peer" key={id.to_string()}>
                    <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::JOINED_CELL, class::PEER_CELL)}>
                        <span class={class::JOINED_NAME} data-test="peer-name" title={name.clone()}>{name}</span>

                        <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::JOINED_FACTS)}>
                            <span
                                class={classes!(class::JOINED_FACT, class::PEER_STATE, format!("livemix-{}", state.short()))}
                                data-test="peer-state"
                                data-state={state.short()}
                            >
                                {self.l10n.text(peer_state_key(state))}
                            </span>

                            if fast {
                                <span
                                    class={class::JOINED_FACT}
                                    data-test="peer-fast"
                                    title={self.l10n.text("peers-fast-hint")}
                                >
                                    {self.l10n.text("peers-fast")}
                                </span>
                            }

                            if faults.any() {
                                <span
                                    class={classes!(class::JOINED_FACT, class::PEER_STATE, class::FAULTED)}
                                    data-test="peer-faults"
                                    data-faults={faults.total().to_string()}
                                    title={self.l10n.msg("peers-faults-hint", &crate::l10n::args([
                                        ("lost", faults.lost),
                                        ("late", faults.late),
                                        ("dropped", faults.dropped),
                                    ]))}
                                >
                                    {self.l10n.msg("peers-faults", &crate::l10n::args([
                                        ("count", faults.total()),
                                    ]))}
                                </span>
                            }

                            if let Some(address) = reading {
                                <span class={classes!(class::JOINED_FACT, class::JOINED_FACT_LONG)} data-test="peer-address" title={address.clone()}>
                                    {address}
                                </span>
                            }
                        </div>
                    </div>

                    <sockel::Button
                        class={classes!(class::JOINED_PRESS, class::JOINED_PRESS_DANGER)}
                        icon={html! { <icon name="trash" class={class::DANGER} /> }}
                        node_ref={if armed { self.peer_anchor.clone() } else { Default::default() }}
                        testid="peer-remove"
                        title={self.l10n.text("peers-remove")}
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::ArmRemovePeer(Some(id))
                        })}
                    />

                    {confirm}
                </div>
            }
        });

        let draft = &self.peer_draft;
        let ready = draft.peer().is_some();
        let peers_empty = self.peers().is_empty();

        let onaddress = link.callback(|e: Event| {
            let input: HtmlInputElement = e.target_unchecked_into();
            Msg::SetPeerDraft(PeerField::Address, input.value())
        });

        let onkey = link.callback(|e: Event| {
            let input: HtmlInputElement = e.target_unchecked_into();
            Msg::SetPeerDraft(PeerField::Key, input.value())
        });

        let onname = link.callback(|e: Event| {
            let input: HtmlInputElement = e.target_unchecked_into();
            Msg::SetPeerDraft(PeerField::Name, input.value())
        });

        let peer_draft = self.peer_adding.then(|| {
            html! {
                <div class={class::PEER_DRAFT} data-test="peer-draft">
                    <input
                        class={classes!(class::INPUT_TEXT, class::SOFT_FIELD)}
                        type="text"
                        data-test="peer-add-address"
                        placeholder={self.l10n.text("peers-add-address")}
                        title={self.l10n.text("peers-add-address-hint")}
                        value={draft.address.clone()}
                        onchange={onaddress}
                    />

                    <input
                        class={classes!(class::INPUT_TEXT, class::SOFT_FIELD)}
                        type="text"
                        data-test="peer-add-name"
                        placeholder={self.l10n.text("peers-add-name")}
                        title={self.l10n.text("peers-add-name-hint")}
                        value={draft.name.clone()}
                        onchange={onname}
                    />

                    <span class={class::JOINED}>
                        <input
                            class={class::INPUT_TEXT}
                            type="text"
                            data-test="peer-add-key"
                            placeholder={self.l10n.text("peers-add-key")}
                            title={self.l10n.text("peers-add-key-hint")}
                            value={draft.key.clone()}
                            onchange={onkey}
                        />

                        <sockel::Button
                            class={class::JOINED_PRESS}
                            icon={html! { <icon name="check" class={classes!(ready.then_some(class::PRIMARY))} /> }}
                            testid="peer-add"
                            disabled={!ready}
                            title={self.l10n.text("peers-add")}
                            onclick={link.callback(|_: MouseEvent| Msg::AddPeer)}
                        />

                        <sockel::Button
                            class={class::JOINED_PRESS}
                            icon={html! { <icon name="x-mark" /> }}
                            testid="peer-add-cancel"
                            title={self.l10n.text("peers-add-cancel")}
                            onclick={link.callback(|_: MouseEvent| Msg::AddingPeer(false))}
                        />
                    </span>
                </div>
            }
        });

        let onadd =
            (!self.peer_adding).then(|| link.callback(|_: MouseEvent| Msg::AddingPeer(true)));

        html! {
            <div class={self.form_class()}>
                <Note
                    text={self.l10n.text("peers-hint")}
                    detail={self.l10n.text("peers-hint-detail")}
                />

                <Banner
                    class={classes!(class::FORM_WIDE, class::BANNER_NOTE)}
                    test="peers-trust"
                    text={self.l10n.text("peers-trust")}
                    detail={self.l10n.text("peers-trust-detail")}
                />

                {own_key}
                {datagrams}
                {datagram_host}
                {datagram_port}

                if unbound {
                    <Banner
                        class={classes!(class::FORM_WIDE, class::BANNER_NOTE)}
                        test="peers-udp-unbound"
                        text={self.l10n.text("peers-udp-unbound")}
                        detail={self.l10n.text("peers-udp-unbound-detail")}
                    />
                }

                {jitter}

                {form::heading(&self.l10n, "peers-joined", None)}

                <EntityTable
                    test="peers-table"
                    class={class::JOINED_LIST}
                    empty={peers_empty.then(|| self.l10n.text("peers-none"))}
                    {onadd}
                    add_test="peer-add-open"
                    add_title={self.l10n.text("peers-add")}
                    add_label={self.l10n.text("peers-add")}
                >
                    {for rows}
                    {peer_draft}
                </EntityTable>
            </div>
        }
    }

    /// Every peer this machine is joined to, in a stable order.
    fn peers(&self) -> Vec<(api::PeerId, api::Peer)> {
        let mut peers = self
            .global
            .configs()
            .borrow()
            .iter()
            .filter_map(|(key, payload)| {
                Some((api::Peer::id_of(key)?, api::Peer::decode(payload)?))
            })
            .collect::<Vec<_>>();

        peers.sort_by_key(|(id, _)| *id);
        peers
    }

    /// What a wait depth is called on the page, which is a count of blocks
    /// except for the one that is not a count.
    fn depth_label(&self, depth: u32) -> AttrValue {
        match depth {
            0 => self.l10n.text("peers-jitter-none").into(),
            depth => AttrValue::from(depth.to_string()),
        }
    }

    fn server_page(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();
        let link = ctx.link();

        let server = self.global.server().borrow();

        let stored = props.server.bind.clone();
        let bind = stored.clone().unwrap_or_else(api::Bind::local);

        let host_menu = self.host_menu.then(|| {
            html! {
                <AddressMenu
                    host={bind.host.clone()}
                    addresses={server.addresses.clone()}
                    prompt={self.l10n.text("server-address")}
                    anchor={self.host_anchor.clone()}
                    test="server-host"
                    on_pick={link.callback(Msg::SetHost)}
                    on_close={link.callback(|()| Msg::HostMenu(false))}
                />
            }
        });

        let host_button = html! {
            <>
                <sockel::Button
                    class={classes!(class::FILL, class::START)}
                    icon={html! { <icon name="globe-alt" /> }}
                    node_ref={self.host_anchor.clone()}
                    testid="server-host"
                    onclick={link.callback(|_: MouseEvent| Msg::HostMenu(true))}
                >
                    <span class={classes!(class::FORM_READING, class::BTN_READING)}>{bind.host.clone()}</span>
                </sockel::Button>
                {host_menu}
            </>
        };

        let auto = bind.is_random();

        let fixed = if auto { SUGGESTED_PORT } else { bind.port };

        let port_field = html! {
            <NumberField<u16>
                class={class::SERVER_PORT_FIELD}
                number={
                    Number::new(Some(fixed), 1, u16::MAX)
                        .label(self.l10n.text("server-port-fixed"))
                        .test("server-port-value")
                }
                on_commit={link.callback(|port: u16| Msg::SetPort(Some(port)))}
            />
        };

        let warning = (!bind.is_local()).then(|| {
            html! {
                <Banner
                    class={classes!(class::FORM_WIDE, class::BANNER_NOTE)}
                    test="server-remote-warning"
                    text={self.l10n.text("server-remote-warning")}
                    detail={self.l10n.text("server-remote-warning-detail")}
                />
            }
        });

        let unset = stored.is_none().then(|| {
            html! {
                <Note
                    class={class::FORM_WIDE}
                    test="server-unset"
                    text={self.l10n.text("server-unset")}
                    detail={self.l10n.text("server-unset-detail")}
                />
            }
        });

        let pending = (!server.overridden && stored != server.binding)
            || ctx.props().server.satellite != server.satellite;

        let satellite = {
            let on = ctx.props().server.satellite;

            self.switched(
                "server-satellite",
                "server-satellite-hint",
                html! {
                    <sockel::Switch {on} testid="server-satellite" on_change={link.callback(Msg::SetSatellite)} />
                },
                None,
            )
        };

        let http_api = {
            let on = ctx.props().server.http_api;

            form::switched_with_mark(
                &self.l10n,
                "server-http-api",
                Some(html! {
                    <ManualHelp text={self.l10n.text("server-http-api-hint")} page="remote-control" />
                }),
                html! {
                    <sockel::Switch {on} testid="server-http-api" on_change={link.callback(Msg::SetHttpApi)} />
                },
                None,
            )
        };

        let action = match &self.restarting {
            Some(Restarting::Following(origin)) => Some(html! {
                <span class={class::FORM_VALUE} data-test="server-restarting">
                    {self.l10n.msg("server-restarting", &args([("url", origin.clone())]))}
                </span>
            }),
            Some(Restarting::Lost) => Some(html! {
                <span class={class::FORM_VALUE} data-test="server-restarting">
                    {self.l10n.text("server-restarting-lost")}
                </span>
            }),
            None if pending => Some(html! {
                <>
                    <sockel::Button
                        variant={sockel::ButtonVariant::Primary}
                        icon={html! { <icon name="arrow-path" /> }}
                        testid="server-apply"
                        onclick={link.callback(|_: MouseEvent| Msg::ApplyRestart)}
                    >
                        {self.l10n.text("server-apply")}
                    </sockel::Button>
                    <span class={class::FORM_HINT}>{self.follow_hint(ctx, &stored)}</span>
                </>
            }),
            None => None,
        };

        let pending_field =
            action.map(|action| self.field("server-pending", "server-pending-hint", action));

        let logs = server.logs.clone().map(|path| {
            let copied = path.clone();

            self.field(
                "server-logs",
                "server-logs-hint",
                html! {
                    <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, ..Default::default() }.classes(), class::FORM_READING_ROW)}>
                        <sockel::Button
                            icon={html! { <icon name="clipboard-document" /> }}
                            testid="server-logs-copy"
                            title={path}
                            onclick={Callback::from(move |_: MouseEvent| crate::ui::copy(&copied))}
                        >
                            {self.l10n.text("server-logs-copy")}
                        </sockel::Button>
                        <sockel::Button
                            icon={html! { <icon name="folder-open" /> }}
                            testid="server-logs-open"
                            onclick={link.callback(|_: MouseEvent| Msg::OpenLogs)}
                        >
                            {self.l10n.text("server-logs-open")}
                        </sockel::Button>
                    </div>
                },
            )
        });

        let address = if server.overridden {
            Html::default()
        } else {
            html! {
                <>
                    {self.setting(
                        "server-address",
                        "server-address-hint",
                        host_button,
                        Some(link.callback(|()| Msg::ClearBind)),
                    )}

                    {self.field("server-port", "server-port-hint", html! {
                        <div class={class::SERVER_PORT} data-test="server-port">
                            <Toggle test="server-port-auto" active={auto} pressed={auto} onclick={link.callback(|_: MouseEvent| Msg::SetPort(None))}>
                                if auto { <icon name="check" /> }
                                {self.l10n.text("server-port-auto")}
                            </Toggle>
                            <Toggle test="server-port-fixed" active={!auto} pressed={!auto} onclick={link.callback(move |_: MouseEvent| Msg::SetPort(Some(fixed)))}>
                                if !auto { <icon name="check" /> }
                                {self.l10n.text("server-port-fixed")}
                            </Toggle>
                            {port_field}
                        </div>
                    })}

                    {warning}
                    {unset}
                </>
            }
        };

        let hint = if server.overridden {
            html! { <Note text={self.l10n.text("server-hint-overridden")} /> }
        } else {
            html! {
                <Note
                    text={self.l10n.text("server-hint")}
                    detail={self.l10n.text("server-hint-detail")}
                />
            }
        };

        html! {
            <div class={self.form_class()}>
                {hint}

                {address}

                if server.overridden {
                    {self.field("server-bound", "server-bound-overridden-hint", html! {
                        <span class={class::FORM_VALUE} data-test="server-overridden">{server.bound.clone()}</span>
                    })}
                } else {
                    {self.reading("server-bound", server.bound.clone())}
                }

                {logs}

                {http_api}
                {satellite}
                {pending_field}
            </div>
        }
    }

    /// What pressing apply will do to this page, said before it is pressed.
    fn follow_hint(&self, ctx: &Context<Self>, stored: &Option<api::Bind>) -> AttrValue {
        let Some(bind) = stored else {
            return self.l10n.text("server-follow-command-line").into();
        };

        if bind.is_random() {
            return self.l10n.text("server-follow-random").into();
        }

        match self.restart_origin(ctx) {
            Some(origin) => {
                AttrValue::from(self.l10n.msg("server-follow", &args([("url", origin)])))
            }
            None => self.l10n.text("server-follow-random").into(),
        }
    }

    /// Where livemix is expected to come back, as a whole origin this page can
    /// be sent to, or `None` if that cannot be worked out from here.
    fn restart_origin(&self, ctx: &Context<Self>) -> Option<String> {
        let bind = ctx.props().server.bind.as_ref()?;

        if bind.is_random() {
            return None;
        }

        let host = if is_wildcard(&bind.host) {
            crate::ui::current_host()?
        } else {
            bind.host.clone()
        };

        let host = if host.contains(':') {
            format!("[{host}]")
        } else {
            host
        };

        Some(format!(
            "{}{host}:{}",
            crate::ui::current_scheme(),
            bind.port
        ))
    }

    /// How soloing listens.
    fn solo_page(&self, ctx: &Context<Self>) -> Html {
        let solo = ctx.props().solo;
        let link = ctx.link();

        let ports = self.global.ports().borrow();

        let monitors = ports
            .values()
            .filter(|p| {
                matches!(p.direction, Direction::Output) && p.monitor && p.kind.channels() > 0
            })
            .map(|p| {
                html! {
                    <StripName
                        target={StripTarget::Port(Direction::Output, p.id)}
                        class={classes!(class::MEMBER_TOKEN, class::PORT_TOKEN)}
                        style={AttrValue::from(p.style.port_style().to_string())}
                        test="solo-monitor"
                        name={AttrValue::from(p.name.clone())} />
                }
            })
            .collect::<Vec<_>>();

        let monitors = if monitors.is_empty() {
            html! {
                <Note
                    test="solo-no-monitors"
                    text={self.l10n.text("solo-no-monitors")}
                    detail={self.l10n.text("solo-no-monitors-detail")}
                />
            }
        } else {
            html! {
                <div class={stack(Gap::Tight)}>
                    <div class={ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, ..Default::default() }.classes()} data-test="solo-monitors">{for monitors}</div>
                    <Note
                        test="solo-monitor-listening"
                        text={self.l10n.text("solo-monitor-listening")}
                    />
                </div>
            }
        };

        let fresh = SoloConfig::default();

        html! {
            <div class={self.form_class()}>
                <Note
                    test="solo-overview"
                    text={self.l10n.text("solo-hint")}
                    detail={self.l10n.text("solo-hint-detail")}
                />

                {form::heading(&self.l10n, "solo-selection", None)}

                {self.setting("solo-tap", "solo-tap-hint", html! {
                    <TapSelect
                        current={solo.insertion}
                        prompt={self.l10n.text("solo-tap")}
                        test="solo-tap"
                        onchange={link.callback(Msg::SetSolo)} />
                }, Some(link.callback(move |()| Msg::SetSolo(fresh.insertion))))}

                {self.switched(
                    "solo-exclusive",
                    "solo-exclusive-hint",
                    self.switch(
                        "solo-exclusive",
                        solo.exclusive,
                        link.callback(Msg::SetSoloExclusive),
                    ),
                    Some(link.callback(move |()| Msg::SetSoloExclusive(fresh.exclusive))),
                )}

                {form::heading(&self.l10n, "solo-delivery", None)}

                {self.switched(
                    "solo-sum",
                    "solo-sum-hint",
                    self.switch("solo-sum", solo.sum, link.callback(Msg::SetSoloSum)),
                    Some(link.callback(move |()| Msg::SetSoloSum(fresh.sum))),
                )}

                {solo.sum.then(|| self.setting("solo-duck", "solo-duck-hint", db_range(
                    "solo-duck",
                    SoloConfig::MIN_DUCK_DB as i32,
                    SoloConfig::MAX_DUCK_DB as i32,
                    solo.duck_db.round() as i32,
                    link.callback(Msg::SetSoloDuck),
                ), Some(link.callback(move |()| Msg::SetSoloDuck(fresh.duck_db.round() as i32)))))}

                {self.setting("solo-level", "solo-level-hint", db_range(
                    "solo-level",
                    SoloConfig::MIN_LEVEL_DB as i32,
                    SoloConfig::MAX_LEVEL_DB as i32,
                    solo.level_db.round() as i32,
                    link.callback(Msg::SetSoloLevel),
                ), Some(link.callback(move |()| Msg::SetSoloLevel(fresh.level_db.round() as i32))))}

                {self.field("solo-monitors", "solo-monitors-hint", monitors)}
            </div>
        }
    }

    fn tracks_page(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let tracks = &ctx.props().tracks;

        let (in_use, pinned, peaks_in_use, peaks_pinned) = {
            let transport = self.global.transport().borrow();
            (
                transport.directory.clone(),
                transport.pinned,
                transport.peaks_directory.clone(),
                transport.peaks_pinned,
            )
        };

        let in_use_hint = if pinned {
            "tracks-directory-pinned-hint"
        } else {
            "tracks-directory-in-use-hint"
        };

        let peaks_in_use_hint = if peaks_pinned {
            "peaks-directory-pinned-hint"
        } else {
            "peaks-directory-in-use-hint"
        };

        let recordings = FolderField {
            label: "tracks-directory",
            detail: "tracks-directory-detail",
            placeholder: "tracks-directory-default",
            reset: "tracks-directory-reset",
            browse: "tracks-directory-browse",
            picker_test: "tracks-directory-picker",
            stored: tracks.directory.as_deref(),
            in_use: &in_use,
            browsing: self.browsing_tracks,
            set: link.callback(Msg::SetTracksDirectory),
            open: link.callback(Msg::BrowseTracksDirectory),
        };

        let peaks = FolderField {
            label: "peaks-directory",
            detail: "peaks-directory-detail",
            placeholder: "peaks-directory-default",
            reset: "peaks-directory-reset",
            browse: "peaks-directory-browse",
            picker_test: "peaks-directory-picker",
            stored: tracks.peaks_directory.as_deref(),
            in_use: &peaks_in_use,
            browsing: self.browsing_peaks,
            set: link.callback(Msg::SetPeaksDirectory),
            open: link.callback(Msg::BrowsePeaksDirectory),
        };

        html! {
            <div class={self.form_class()}>
                <Note
                    text={self.l10n.text("tracks-directory-hint")}
                    detail={self.l10n.text("tracks-directory-hint-detail")}
                />

                if !pinned {
                    {self.folder_field(recordings)}
                }

                {self.field("tracks-directory-in-use", in_use_hint, html! {
                    <span class={class::FORM_READING} data-test="tracks-directory-in-use">
                        {if in_use.is_empty() {
                            self.l10n.text("tracks-directory-none").to_string()
                        } else {
                            in_use.clone()
                        }}
                    </span>
                })}

                if !peaks_pinned {
                    {self.folder_field(peaks)}
                }

                {self.field("peaks-directory-in-use", peaks_in_use_hint, html! {
                    <span class={class::FORM_READING} data-test="peaks-directory-in-use">
                        {if peaks_in_use.is_empty() {
                            self.l10n.text("peaks-directory-none").to_string()
                        } else {
                            peaks_in_use.clone()
                        }}
                    </span>
                })}

                {self.chooser("tracks-take-format", "tracks-take-format-hint",
                    api::TakeFormat::ALL
                        .into_iter()
                        .map(|format| {
                            let (key, label) = match format {
                                api::TakeFormat::Wav => ("wav", "tracks-take-format-wav"),
                                api::TakeFormat::FlacAfterStop => (
                                    "flac-after-stop",
                                    "tracks-take-format-flac-after-stop",
                                ),
                                api::TakeFormat::FlacRecorded => (
                                    "flac-recorded",
                                    "tracks-take-format-flac-recorded",
                                ),
                            };

                            Choice::new(format, self.l10n.text(label)).key(key)
                        })
                        .collect(),
                    ctx.props().tracks.take_format,
                    link.callback(Msg::SetTakeFormat),
                    link.callback(|()| {
                        Msg::SetTakeFormat(api::TracksConfig::default().take_format)
                    }))}

                <div class={class::FORM_RULE} />

                {self.chooser("tracks-zoom-focus", "tracks-zoom-focus-hint",
                    self.named(api::ZoomFocus::ALL, |focus| match focus {
                        api::ZoomFocus::Playhead => "tracks-zoom-focus-playhead",
                        api::ZoomFocus::Pointer => "tracks-zoom-focus-pointer",
                    }),
                    ctx.props().tracks.zoom_focus,
                    link.callback(Msg::SetZoomFocus),
                    link.callback(|()| {
                        Msg::SetZoomFocus(api::TracksConfig::default().zoom_focus)
                    }))}

                {self.switched(
                    "tracks-return",
                    "tracks-return-hint",
                    self.switch(
                        "tracks-return",
                        ctx.props().tracks.return_on_stop,
                        link.callback(Msg::SetReturnOnStop),
                    ),
                    Some(link.callback(|()| {
                        Msg::SetReturnOnStop(api::TracksConfig::default().return_on_stop)
                    })),
                )}
            </div>
        }
    }

    /// A folder on the desk's computer: typed, or picked by browsing from the
    /// stored one, or from the one in use while none is stored.
    fn folder_field(&self, field: FolderField<'_>) -> Html {
        let value = field
            .stored
            .map(|path| path.display().to_string())
            .unwrap_or_default();

        let browse_from = if value.is_empty() {
            field.in_use.to_owned()
        } else {
            value.clone()
        };

        let set = field.set;
        let onreset = set.reform(|()| String::new());
        let open = field.open.reform(|_: MouseEvent| true);
        let on_dismiss = field.open.reform(|()| false);

        let on_choose = {
            let set = set.clone();
            let open = field.open.clone();

            Callback::from(move |path: String| {
                set.emit(path);
                open.emit(false);
            })
        };

        self.setting(
            field.label,
            field.detail,
            html! {
                <>
                <TextInput
                    test={field.label}
                    placeholder={self.l10n.text(field.placeholder)}
                    reset_title={self.l10n.text(field.reset)}
                    {value}
                    {onreset}
                    onchange={set.clone()}
                >
                    <sockel::Button
                        icon={html! { <icon name="folder-open" /> }}
                        testid={field.browse}
                        title={self.l10n.text(field.browse)}
                        label={self.l10n.text(field.browse)}
                        haspopup="true"
                        expanded={field.browsing}
                        onclick={open}
                    />
                </TextInput>
                if field.browsing {
                    <sockel::FileBrowser
                        open=true
                        mode={sockel::FileBrowserMode::Folder}
                        testid={field.picker_test}
                        path={browse_from}
                        title={self.l10n.text(field.label)}
                        list={self.list_folders()}
                        {on_choose}
                        {on_dismiss}
                    />
                }
                </>
            },
            None,
        )
    }

    /// Lists a folder on the desk's computer for a folder browser, which
    /// names folders by their paths there.
    fn list_folders(&self) -> Callback<sockel::ListRequest> {
        let global = self.global.clone();
        let unreadable = self.l10n.text("folder-unreadable").to_string();

        Callback::from(move |request: sockel::ListRequest| {
            let unreadable = unreadable.clone();
            let reply = request.reply;

            global.list_folders(
                folder_of(&request.path),
                Callback::from(move |response| reply.emit(listing(response, &unreadable))),
            );
        })
    }

    /// Colours and what the toolbar carries: the two things on this page
    /// that say how the desk looks. Window positions were once set here
    /// too, and are not: they are saved with the session, and the press
    /// that puts them back is on the File menu above.
    fn appearance_page(&self, ctx: &Context<Self>) -> Html {
        let themes = Theme::ALL
            .into_iter()
            .map(|theme| Choice::new(theme, self.l10n.text(theme.label())).key(theme.key()))
            .collect::<Vec<_>>();

        html! {
            <div class={self.form_class()}>
                <Note
                    text={self.l10n.text("appearance-hint")}
                    detail={self.l10n.text("appearance-hint-detail")}
                />

                {self.chooser("theme", "theme-hint",
                    themes,
                    ctx.props().theme.theme,
                    ctx.link().callback(Msg::SetTheme),
                    ctx.link().callback(|()| Msg::SetTheme(Theme::default())))}

                {form::heading(&self.l10n, "toolbar-title", None)}

                <Note
                    text={self.l10n.text("toolbar-hint")}
                    detail={self.l10n.text("toolbar-hint-detail")}
                />

                {for ToolbarItem::ALL.into_iter().map(|item| self.toolbar_row(ctx, item))}
            </div>
        }
    }

    /// The templates a strip can borrow instead of saying its own rows, and the
    /// one editor they are built in. Global rather than per session, because
    /// the strip that borrows one is.
    fn strip_templates_page(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let templates = self.templates.templates();
        let ids = templates.ids();

        let rows = ids.clone().into_iter().map(|id| {
            let open = self.template_open == Some(id);
            let armed = self.confirm_template == Some(id);
            let name = templates.get(id).map(|t| t.name.clone()).unwrap_or_default();

            let confirm = armed.then(|| {
                html! {
                    <Confirm
                        prompt={self.l10n.text("strip-template-remove-prompt")}
                        cost={self.l10n.msg(
                            "strip-template-remove-cost",
                            &args([("name", self.templates.name_of(id, &self.l10n).as_str())]),
                        )}
                        action={self.l10n.text("strip-template-remove")}
                        anchor={self.template_anchor.clone()}
                        onconfirm={link.callback(move |()| Msg::RemoveTemplate(id))}
                        oncancel={link.callback(|()| Msg::ArmRemoveTemplate(None))}
                        test="strip-template-remove-confirm"
                    />
                }
            });

            html! {
                <div class={classes!(class::ENTITY_ROW, class::JOINED_ROW)} data-test="strip-template-row" key={id.to_string()}>
                    <TextInput
                        class={class::STRIP_TEMPLATE_FIELD}
                        value={name}
                        test="strip-template-name"
                        title={self.l10n.text("strip-template-name")}
                        placeholder={self.l10n.text("strip-template-untitled")}
                        onchange={link.callback(move |name| Msg::SetTemplateName(id, name))}
                    >
                        <sockel::Button
                            class={classes!(class::JOINED_PRESS, open.then_some(class::ACTIVE))}
                            icon={html! { <icon name="pencil-square" /> }}
                            pressed={open}
                            testid="strip-template-open"
                            title={self.l10n.text("strip-template-open")}
                            onclick={link.callback(move |_: MouseEvent| {
                                Msg::OpenTemplate((!open).then_some(id))
                            })}
                        />

                        <sockel::Button
                            class={classes!(class::JOINED_PRESS, class::JOINED_PRESS_DANGER)}
                            icon={html! { <icon name="trash" class={class::DANGER} /> }}
                            node_ref={if armed { self.template_anchor.clone() } else { Default::default() }}
                            testid="strip-template-remove"
                            title={self.l10n.text("strip-template-remove")}
                            onclick={link.callback(move |_: MouseEvent| {
                                Msg::ArmRemoveTemplate(Some(id))
                            })}
                        />
                    </TextInput>

                    {confirm}
                </div>
            }
        });

        let editor = self.template_open.and_then(|id| {
            let template = templates.get(id)?;

            Some(html! {
                <>
                    {form::named_heading(self.templates.name_of(id, &self.l10n), None)}

                    <LayoutEditor
                        test="strip-template-layout"
                        layout={template.layout.clone()}
                        onchange={link.callback(move |layout| Msg::SetTemplateLayout(id, layout))}
                    />
                </>
            })
        });

        html! {
            <div class={self.form_class()}>
                <Note
                    text={self.l10n.text("strip-templates-hint")}
                    detail={self.l10n.text("strip-templates-hint-detail")}
                />

                <EntityTable
                    test="strip-templates-table"
                    class={class::JOINED_LIST}
                    empty={ids.is_empty().then(|| self.l10n.text("strip-templates-none"))}
                    empty_test="strip-templates-none"
                    onadd={link.callback(|_: MouseEvent| Msg::AddTemplate)}
                    add_test="strip-template-add"
                    add_title={self.l10n.text("strip-template-add")}
                    add_label={self.l10n.text("strip-template-add")}
                >
                    {for rows}
                </EntityTable>

                {editor}
            </div>
        }
    }

    /// One item of the toolbar, switched on or off. Everything the bar can
    /// be told to stop showing is here; what is not on the list is not a
    /// setting, and [`Toolbar`](crate::components::Toolbar) says why.
    fn toolbar_row(&self, ctx: &Context<Self>, item: ToolbarItem) -> Html {
        let link = ctx.link();
        let shown = ctx.props().toolbar.shows(item);

        self.switched(
            item.label(),
            item.hint(),
            self.switch(
                item.test(),
                shown,
                link.callback(move |shown| Msg::SetToolbarItem(item, shown)),
            ),
            Some(link.callback(move |()| Msg::SetToolbarItem(item, true))),
        )
    }

    fn autostart(&self) -> GlobalAutostart {
        *self.global.autostart().borrow()
    }

    /// One named setting, with its explanation beside its name, that has no
    /// default to be put back: a reading, a list of what is set elsewhere, or an
    /// action.
    fn field(&self, label: &str, hint: &str, control: Html) -> Html {
        self.setting(label, hint, control, None)
    }

    /// One named setting, restored to `reset` by a double-click anywhere in it.
    fn setting(&self, label: &str, hint: &str, control: Html, reset: Option<Callback<()>>) -> Html {
        form::setting(&self.l10n, label, hint, control, reset)
    }

    /// [`Self::setting`] for an on/off [`sockel::Switch`], which sits beside its label
    /// where a form is narrow.
    fn switched(
        &self,
        label: &str,
        hint: &str,
        control: Html,
        reset: Option<Callback<()>>,
    ) -> Html {
        form::switched(&self.l10n, label, hint, control, reset)
    }

    /// One reported value, named. A field of the page's own form rather than a
    /// row of a block set into it: what the graph reports and what livemix asks
    /// of it are the same shape, so they line up in the same two columns.
    fn reading(&self, label: &str, value: impl Into<AttrValue>) -> Html {
        self.named_reading(self.l10n.text(label).into(), value)
    }

    /// [`Self::reading`] with the label already resolved, for a row whose name
    /// is not one fixed key — the clock page, which reads in the running
    /// backend's vocabulary. See [`Self::word`].
    fn named_reading(&self, label: AttrValue, value: impl Into<AttrValue>) -> Html {
        form::named_reading(
            label,
            html! { <span class={class::FORM_VALUE}>{value.into()}</span> },
        )
    }

    /// [`Self::reading`] for the last of a run that a rule follows.
    fn closing_reading(&self, label: &str, value: impl Into<AttrValue>) -> Html {
        form::closing_reading(
            self.l10n.text(label).into(),
            html! { <span class={class::FORM_VALUE}>{value.into()}</span> },
        )
    }

    /// A button per choice, with the current one marked. The same shape the
    /// insertion toggles on the per-strip dialog have, so every page in the
    /// application reads alike.
    /// One answer among several. `row` says it stands in a segmented table,
    /// which takes its columns from the table rather than laying itself out.
    fn choice(
        &self,
        label: impl Into<Html>,
        active: bool,
        row: bool,
        on_pick: Callback<()>,
    ) -> Html {
        let label = label.into();
        let onclick = on_pick.reform(|_: MouseEvent| ());

        html! {
            <Toggle
                class={classes!(row.then_some(class::SEGMENTED_ROW))}
                {active}
                pressed={active}
                {onclick}
            >
                {label}
            </Toggle>
        }
    }

    /// A setting that is on or off, as the one button it is; see
    /// [`sockel::Switch`], which is the control and the reasoning it carries.
    fn switch(&self, test: &'static str, on: bool, onchange: Callback<bool>) -> Html {
        html! { <sockel::Switch {on} on_change={onchange} testid={test} /> }
    }

    /// A choice and the field belonging to it, on one row: Custom with the
    /// address typed into it, Fixed with the port.
    fn named<T, const N: usize>(
        &self,
        all: [T; N],
        key: impl Fn(T) -> &'static str,
    ) -> Vec<Choice<T>>
    where
        T: Copy,
    {
        all.into_iter()
            .map(|value| Choice::new(value, self.l10n.text(key(value))))
            .collect()
    }

    fn chooser<T>(
        &self,
        key: &'static str,
        hint: &'static str,
        options: Vec<Choice<T>>,
        current: T,
        on_change: Callback<T>,
        reset: Callback<()>,
    ) -> Html
    where
        T: Copy + PartialEq + 'static,
    {
        form::chooser(&self.l10n, key, hint, options, current, on_change, reset)
    }

    /// [`Self::chooser`] for a set that is only *nearly* closed, which gets a
    /// field under its answers.
    #[expect(clippy::too_many_arguments, reason = "a form row is what it holds")]
    fn chooser_with<T>(
        &self,
        key: &'static str,
        hint: &'static str,
        options: Vec<Choice<T>>,
        current: T,
        on_change: Callback<T>,
        reset: Callback<()>,
        custom: Option<Number<T>>,
    ) -> Html
    where
        T: Copy + PartialEq + 'static,
    {
        form::chooser_with(
            &self.l10n, key, hint, options, current, on_change, reset, custom,
        )
    }

    /// What the wanted size would mean, said in the units the choice is actually
    /// made in.
    fn wanted_hint(&self, wanted: Option<u32>, rate: Option<u32>, shared: bool) -> AttrValue {
        let Some(wanted) = wanted else {
            return self.word("clock-auto-hint", shared);
        };

        match latency_ms(wanted, rate) {
            Some(ms) => AttrValue::from(self.l10n.msg(
                "clock-wanted-hint",
                &args([("frames", wanted.to_string()), ("ms", ms)]),
            )),
            None => self.l10n.text("clock-wanted-hint-no-rate").into(),
        }
    }

    /// Said when the wanted size is outside the window the graph reports it will
    /// negotiate.
    fn out_of_range(&self, wanted: Option<u32>, clock: &api::GraphClockEvent) -> Option<Html> {
        let wanted = wanted?;
        let (min, max) = (clock.min_quantum?, clock.max_quantum?);

        if (min..=max).contains(&wanted) {
            return None;
        }

        let args = args([
            ("frames", wanted.to_string()),
            ("min", min.to_string()),
            ("max", max.to_string()),
        ]);

        Some(html! {
            <Note
                text={self.l10n.msg("clock-out-of-range", &args)}
                detail={self.l10n.msg("clock-out-of-range-detail", &args)}
            />
        })
    }

    /// The rate livemix asks for, as a row.
    fn rate_setting(&self, ctx: &Context<Self>, current: Option<u32>) -> Html {
        let link = ctx.link();

        let mut options = vec![Choice::new(None, self.l10n.text("clock-auto")).key("auto")];

        let hz = |rate: u32| {
            self.l10n
                .msg("clock-hz", &args([("rate", rate.to_string())]))
        };

        options.extend(
            GraphConfig::RATES
                .into_iter()
                .map(|rate| Choice::new(Some(rate), hz(rate)).key(rate.to_string())),
        );

        if let Some(rate) = current {
            include_current(&mut options, current, hz(rate), rate.to_string());
        }

        let custom = Number::over(current, GraphConfig::MIN_RATE, GraphConfig::MAX_RATE, Some)
            .title(self.l10n.text("number-custom"))
            .unit(self.l10n.text("unit-hz"));

        self.chooser_with(
            "clock-wanted-rate",
            "clock-wanted-rate-hint",
            options,
            current,
            link.callback(Msg::SetRate),
            link.callback(|()| Msg::SetRate(GraphConfig::default().rate)),
            Some(custom),
        )
    }

    /// Said when a rate was asked for and something else is running.
    fn rate_refused(
        &self,
        wanted: Option<u32>,
        clock: &api::GraphClockEvent,
        shared: bool,
    ) -> Option<Html> {
        let wanted = wanted?;
        let running = clock.rate?;

        if running == wanted {
            return None;
        }

        let args = args([
            ("rate", wanted.to_string()),
            ("running", running.to_string()),
        ]);
        let key = match shared {
            true => "clock-rate-refused",
            false => "clock-rate-refused-device",
        };

        Some(html! {
            <Note
                text={self.l10n.msg(key, &args)}
                detail={self.l10n.msg(&format!("{key}-detail"), &args)}
            />
        })
    }

    /// Store the meter settings. Nothing is drawn from this: the page is
    /// controlled, so what is shown is whatever comes back.
    fn store_meters(&mut self, ctx: &Context<Self>, next: MeterConfig) -> bool {
        if next == ctx.props().meters {
            return false;
        }

        let Some(payload) = next.encode() else {
            return false;
        };

        self.global
            .set_config(MeterConfig::KEY, payload, MeterConfig::SCOPE);

        false
    }

    /// Store how every analyzer is read. See [`Settings::store_meters`].
    fn store_analyzer(&mut self, ctx: &Context<Self>, next: AnalyzerConfig) -> bool {
        if next == ctx.props().analyzer {
            return false;
        }

        let Some(payload) = next.encode() else {
            return false;
        };

        self.global
            .set_config(AnalyzerConfig::KEY, payload, AnalyzerConfig::SCOPE);

        false
    }

    /// Store which desk this browser reads. See [`Settings::store_meters`].
    /// Store what the toolbar shows. See [`Settings::store_theme`].
    fn store_toolbar(&mut self, ctx: &Context<Self>, next: ToolbarConfig) -> bool {
        if next == ctx.props().toolbar {
            return false;
        }

        let Some(payload) = next.encode() else {
            return false;
        };

        self.global
            .set_config(ToolbarConfig::KEY, payload, ToolbarConfig::SCOPE);

        false
    }

    fn store_theme(&mut self, ctx: &Context<Self>, next: ThemeConfig) -> bool {
        if next == ctx.props().theme {
            return false;
        }

        let Some(payload) = next.encode() else {
            return false;
        };

        self.global
            .set_config(ThemeConfig::KEY, payload, ThemeConfig::SCOPE);

        false
    }

    /// Store how soloing listens. See [`Settings::store_meters`].
    fn store_solo(&mut self, ctx: &Context<Self>, next: SoloConfig) -> bool {
        if next == ctx.props().solo {
            return false;
        }

        let Some(payload) = next.encode() else {
            return false;
        };

        self.global
            .set_config(SoloConfig::KEY, payload, SoloConfig::SCOPE);

        false
    }

    /// Change one part of the stored address, starting from livemix's own
    /// default where nothing is stored yet.
    fn store_bind(&mut self, ctx: &Context<Self>, edit: impl FnOnce(&mut api::Bind)) {
        let mut bind = ctx
            .props()
            .server
            .bind
            .clone()
            .unwrap_or_else(api::Bind::local);

        edit(&mut bind);

        self.store_server(
            ctx,
            api::ServerConfig {
                bind: Some(bind),
                ..ctx.props().server.clone()
            },
        );
    }

    /// Store the tracks settings, built from what is in the props.
    fn edit_peer_config(&self, edit: impl FnOnce(&mut api::PeerConfig) -> bool) -> bool {
        let mut mine = self
            .global
            .configs()
            .borrow()
            .get(&api::PeerConfig::KEY)
            .and_then(api::PeerConfig::decode)
            .unwrap_or_default();

        if !edit(&mut mine) {
            return false;
        }

        let Some(payload) = mine.encode() else {
            return false;
        };

        self.global
            .set_config(api::PeerConfig::KEY, payload, api::PeerConfig::SCOPE);

        true
    }

    fn store_tracks(&mut self, ctx: &Context<Self>, next: api::TracksConfig) {
        if next == ctx.props().tracks {
            return;
        }

        if let Some(payload) = next.encode() {
            self.global
                .set_config(api::TracksConfig::KEY, payload, api::TracksConfig::SCOPE);
        }
    }

    /// Persist server settings. An explicit address moves the live listener;
    /// clearing it or changing satellite mode takes effect after restart.
    fn store_server(&mut self, ctx: &Context<Self>, next: api::ServerConfig) {
        if next == ctx.props().server {
            return;
        }

        let Some(payload) = next.encode() else {
            return;
        };

        self.global
            .set_config(api::ServerConfig::KEY, payload, api::ServerConfig::SCOPE);
    }

    /// The device picker, and everything about whichever device it names.
    fn device_setting(&self, ctx: &Context<Self>, clock: &api::GraphClockEvent) -> Html {
        let link = ctx.link();
        let devices = self.devices(clock.backend);

        let heading = form::heading(
            &self.l10n,
            "clock-devices",
            Some(html! {
                <Help text={self.l10n.text("clock-devices-hint")} />
            }),
        );

        if devices.is_empty() {
            return html! {
                <>
                    {heading}
                    <span class={class::FORM_HINT}>{self.l10n.text("clock-device-none")}</span>
                </>
            };
        }

        let mut options = vec![Choice::new(
            String::new(),
            self.l10n.text("clock-device-pick"),
        )];

        let stored = self.device_periods();

        for device in &devices {
            let label = match device.role {
                Some(api::Role::Sink) => AttrValue::from(self.l10n.msg(
                    "clock-device-playback",
                    &args([("device", device.label.clone())]),
                )),
                Some(api::Role::Source) => AttrValue::from(self.l10n.msg(
                    "clock-device-capture",
                    &args([("device", device.label.clone())]),
                )),
                None => AttrValue::from(device.label.clone()),
            };

            let label = match stored.get(&device.name) {
                Some(period) => AttrValue::from(self.l10n.msg(
                    "clock-device-at",
                    &args([
                        ("device", label.to_string()),
                        ("frames", period.to_string()),
                    ]),
                )),
                None => label,
            };

            options.push(Choice::new(device.name.clone(), label));
        }

        let picker = html! {
            <Select<String>
                current={self.device.clone()}
                {options}
                prompt={self.l10n.text("clock-device")}
                help={self.l10n.text("clock-device-hint")}
                test="clock-device"
                onchange={link.callback(Msg::PickDevice)}
            />
        };

        let picker = html! {
            <>
                {heading}
                {self.setting("clock-device", "clock-device-hint", picker, None)}
            </>
        };

        let Some(chosen) = devices.iter().find(|device| device.name == self.device) else {
            return picker;
        };

        let label = &chosen.label;

        let rate = chosen.rate;

        let reports = chosen.periods;

        let wanted = stored.get(&chosen.name);
        let open = self.device_sizes_open;

        let menu = open.then(|| {
            html! {
                <BufferSizes
                    anchor={self.device_sizes_anchor.clone()}
                    quantum={wanted}
                    {rate}
                    periods={reports}
                    on_pick={link.callback(Msg::SetDevicePeriod)}
                    on_close={link.callback(|()| Msg::ToggleDeviceSizes(false))}
                />
            }
        });

        let size_label = match wanted {
            Some(period) => AttrValue::from(
                self.l10n
                    .msg("clock-frames", &args([("frames", period.to_string())])),
            ),
            None => self.l10n.text("clock-device-desk").into(),
        };

        let readings = html! {
            <>
                {self.reading("clock-device-running", match chosen.running {
                    Some(period) => frames(&self.l10n, Some(period), rate),
                    None => self.l10n.text("clock-device-closed").into(),
                })}

                {self.reading("clock-device-buffer", match chosen.buffer {
                    Some(buffer) => frames(&self.l10n, Some(buffer), rate),
                    None => self.l10n.text("clock-device-closed").into(),
                })}

                {self.reading("clock-device-rate", hz(&self.l10n, rate))}
                {self.reading("clock-device-channels", match chosen.channels {
                    Some(channels) => AttrValue::from(self.l10n.msg(
                        "clock-device-channels-value",
                        &args([("channels", channels.to_string())]),
                    )),
                    None => self.l10n.text("clock-unknown").into(),
                })}
                {self.reading("clock-device-default",
                    frames(&self.l10n, reports.map(|p| p.default), rate))}

                {self.reading("clock-device-range", match reports {
                    Some(periods) => AttrValue::from(self.l10n.msg(
                        "clock-limits-value-step",
                        &args([
                            ("min", periods.min.to_string()),
                            ("max", periods.max.to_string()),
                            ("step", periods.fundamental.to_string()),
                        ]),
                    )),
                    None => self.l10n.text("clock-unknown").into(),
                })}
            </>
        };

        html! {
            <>
                {picker}
                {readings}

                {form::setting_with_mark(
                    &self.l10n,
                    "clock-device-size",
                    Some(html! {
                        <Help text={AttrValue::from(self.l10n.msg(
                            "clock-device-size-hint",
                            &args([("device", label.clone())]),
                        ))} />
                    }),
                    html! {
                        <>
                            <sockel::Button
                                class={classes!(class::VALUE_SELECT, class::FILL, class::SOFT_FIELD)}
                                icon={html! { <icon name="chevron-down" /> }}
                                trailing=true
                                spread=true
                                node_ref={self.device_sizes_anchor.clone()}
                                haspopup="menu"
                                expanded={open}
                                testid="clock-device-size"
                                onclick={link.callback(move |_: MouseEvent| Msg::ToggleDeviceSizes(!open))}
                            >
                                {size_label}
                            </sockel::Button>
                            {menu}
                        </>
                    },
                    Some(link.callback(|()| Msg::SetDevicePeriod(None))),
                )}

                {self.device_out_of_range(wanted, reports)}
                {self.device_running(wanted, chosen.running, reports)}
            </>
        }
    }

    /// Said when the size asked of a device is outside what that device reports
    /// it will take.
    fn device_out_of_range(
        &self,
        wanted: Option<u32>,
        reports: Option<api::graph::Periods>,
    ) -> Option<Html> {
        let wanted = wanted?;
        let periods = reports?;

        if (periods.min..=periods.max).contains(&wanted) {
            return None;
        }

        let args = args([
            ("frames", wanted.to_string()),
            ("min", periods.min.to_string()),
            ("max", periods.max.to_string()),
        ]);

        Some(html! {
            <Note
                text={self.l10n.msg("clock-device-out-of-range", &args)}
                detail={self.l10n.msg("clock-device-out-of-range-detail", &args)}
            />
        })
    }

    /// Said when a device is running at something other than the size asked of
    /// it, in whichever of the two ways that happens.
    fn device_running(
        &self,
        wanted: Option<u32>,
        running: Option<u32>,
        reports: Option<api::graph::Periods>,
    ) -> Option<Html> {
        let wanted = wanted?;
        let running = running?;
        let hint = device_running_hint(wanted, running, reports)?;

        let args = args([
            ("frames", wanted.to_string()),
            ("running", running.to_string()),
            (
                "fundamental",
                reports.map_or_else(String::new, |p| p.fundamental.to_string()),
            ),
        ]);

        Some(html! {
            <Note
                text={self.l10n.msg(hint, &args)}
                detail={self.l10n.msg(&format!("{hint}-detail"), &args)}
            />
        })
    }

    /// What each device has been asked to run at, as stored.
    fn device_periods(&self) -> api::DevicePeriods {
        self.global
            .configs()
            .borrow()
            .get(&api::DevicePeriods::KEY)
            .and_then(api::DevicePeriods::decode)
            .unwrap_or_default()
    }

    /// Every device livemix could open, as the picker lists them.
    fn devices(&self, backend: Option<api::AudioBackendKind>) -> Vec<Device> {
        devices_of(self.global.graph_nodes().borrow().values(), backend)
    }

    /// Store what livemix wants of the clock. Storing is not applying: what
    /// reaches the graph is the force below, or enforcement.
    fn store_graph(&mut self, ctx: &Context<Self>, next: GraphConfig) -> bool {
        if next == ctx.props().graph {
            return false;
        }

        let Some(payload) = next.encode() else {
            return false;
        };

        self.global
            .set_config(GraphConfig::KEY, payload, GraphConfig::SCOPE);

        false
    }
}

/// What the page is waiting for, once a restart has been asked for.
enum Restarting {
    Following(String),
    Lost,
}

/// What pressing Fixed starts from when no port has been chosen.
const SUGGESTED_PORT: u16 = 8140;

/// Whether a host stands for "every interface" rather than for one of them.
fn is_wildcard(host: &str) -> bool {
    host == api::Bind::ANY || host == "::"
}

/// A slider in whole decibels, reading out what it is set to.
fn db_range(test: &'static str, min: i32, max: i32, value: i32, on_change: Callback<i32>) -> Html {
    let oninput = on_change.reform(move |e: InputEvent| {
        let input: HtmlInputElement = e.target_unchecked_into();
        str::parse::<i32>(&input.value()).unwrap_or(0)
    });

    let label = format!("{value} dB");
    let fill = f64::from(value - min) / f64::from((max - min).max(1)) * 100.0;

    html! {
        <div class={ClusterProps { gap: Gap::Medium, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes()}>
            <input
                class={classes!(class::FORM_RANGE_INPUT, class::BANDED)}
                type="range"
                data-test={test}
                style={format!("--range-from:0%;--range-to:{fill:.2}%")}
                min={min.to_string()}
                max={max.to_string()}
                value={value.to_string()}
                {oninput} />
            <span class={class::FORM_RANGE_VALUE}>{label}</span>
        </div>
    }
}

/// The answers of a setting whose names are *values*: a number with a unit on
/// it, which is the same in every language livemix is read in — exactly as a
/// plugin parameter's reading is.
fn valued<T, const N: usize>(all: [T; N], label: impl Fn(T) -> &'static str) -> Vec<Choice<T>>
where
    T: Copy,
{
    all.into_iter()
        .map(|value| Choice::new(value, label(value)))
        .collect()
}

/// Every device livemix could open, as the buffer-size picker lists them: the
/// name it is published under, and what a person calls it.
fn devices_of<'a>(
    nodes: impl Iterator<Item = &'a api::GraphNode>,
    backend: Option<api::AudioBackendKind>,
) -> Vec<Device> {
    let mut devices = nodes
        .filter(|node| node.backend_kind() == backend)
        .filter_map(|node| {
            Some(Device {
                name: node.name()?.to_owned(),
                label: node.label(),
                role: node.role(),
                periods: node.periods(),
                running: node.running_period(),
                buffer: node.buffer_frames(),
                rate: node.rate(),
                channels: node.channels(),
            })
        })
        .collect::<Vec<_>>();

    devices.sort_by(|a, b| a.label.cmp(&b.label).then_with(|| a.name.cmp(&b.name)));
    devices
}

/// What a device's row has to say about running at something other than the
/// size asked of it, as the message to say it with.
fn device_running_hint(
    wanted: u32,
    running: u32,
    reports: Option<api::graph::Periods>,
) -> Option<&'static str> {
    if running == wanted {
        return None;
    }

    if let Some(periods) = reports {
        if !(periods.min..=periods.max).contains(&wanted) {
            return None;
        }

        if periods.fit(wanted) == running {
            return Some("clock-rounded");
        }
    }

    Some("clock-device-refused")
}

/// One device the picker offers.
struct Device {
    name: String,
    label: String,
    role: Option<api::Role>,
    periods: Option<api::graph::Periods>,
    running: Option<u32>,
    buffer: Option<u32>,
    rate: Option<u32>,
    channels: Option<u32>,
}

/// Whether the clock page's two remedies are live: holding the size against
/// whatever else moves it, and writing it to the clock now.
fn remedies(control: api::QuantumControl, writable: bool, at_wanted: bool) -> (bool, bool) {
    let shared = control.is_shared();

    (shared, shared && writable && !at_wanted)
}

/// A path on the desk's machine as the desk names its folders.
fn folder_of(path: &str) -> String {
    path.replace('\\', "/").trim_matches('/').to_owned()
}

/// A folder as a path on the desk's machine: under `/`, or a Windows one
/// with its drive first and nothing at all for the drives.
fn path_of(folder: &str, windows: bool) -> String {
    if !windows {
        return format!("/{folder}");
    }

    let path = folder.replace('/', "\\");

    if path.is_empty() || path.contains('\\') {
        path
    } else {
        format!("{path}\\")
    }
}

/// The desk's answer as a folder browser lists it: its folders as
/// directories, under their paths on the desk's machine, with the user's
/// own folders as places, and a folder it cannot read as `unreadable`.
fn listing(
    response: api::ListFoldersResponse,
    unreadable: &str,
) -> Result<sockel::Listing, String> {
    if response.refusal.is_some() {
        return Err(unreadable.to_owned());
    }

    let windows = !response.path.starts_with('/');

    let entries = response
        .folders
        .iter()
        .map(|child| sockel::ListingEntry {
            name: folder_leaf(child).to_owned(),
            kind: sockel::EntryKind::Directory,
            size: None,
        })
        .collect();

    let places = response
        .places
        .iter()
        .map(|place| sockel::Place::new(place_kind(place.kind), path_of(&place.folder, windows)))
        .collect();

    let parent =
        (!response.folder.is_empty()).then(|| path_of(parent_folder(&response.folder), windows));

    Ok(sockel::Listing {
        path: response.path,
        parent,
        separator: if windows { "\\" } else { "/" }.to_owned(),
        entries,
        file: None,
        places,
        notice: None,
    })
}

fn place_kind(kind: api::PlaceKind) -> sockel::PlaceKind {
    match kind {
        api::PlaceKind::Home => sockel::PlaceKind::Home,
        api::PlaceKind::Desktop => sockel::PlaceKind::Desktop,
        api::PlaceKind::Documents => sockel::PlaceKind::Documents,
        api::PlaceKind::Downloads => sockel::PlaceKind::Downloads,
        api::PlaceKind::Music => sockel::PlaceKind::Music,
        api::PlaceKind::Pictures => sockel::PlaceKind::Pictures,
        api::PlaceKind::Videos => sockel::PlaceKind::Videos,
    }
}

/// One folder setting, by the keys its words and test hooks are under.
struct FolderField<'a> {
    /// The setting's name and its test hook.
    label: &'static str,
    detail: &'static str,
    placeholder: &'static str,
    reset: &'static str,
    /// The browse button's words and its test hook.
    browse: &'static str,
    picker_test: &'static str,
    stored: Option<&'a std::path::Path>,
    in_use: &'a str,
    browsing: bool,
    set: Callback<String>,
    open: Callback<bool>,
}

/// The l10n key naming where a link stands. A `match` rather than a formatted
/// key, so a state added later is a compile error here rather than a missing
/// string — and there is one set of words for it, which is the whole point of
/// there being one state.
fn peer_state_key(state: api::PeerState) -> &'static str {
    match state {
        api::PeerState::Connecting => "peer-connecting",
        api::PeerState::Connected => "peer-connected",
        api::PeerState::Down => "peer-down",
        api::PeerState::Refused => "peer-refused",
    }
}

/// How much disk a set-aside take is holding, which is what somebody deciding
/// whether to keep it is weighing.
pub(crate) fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "kB", "MB", "GB"];

    let mut value = bytes as f64;
    let mut unit = 0;

    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }

    match unit {
        0 => format!("{bytes} B"),
        _ => format!("{value:.1} {}", UNITS[unit]),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Settings, SettingsTab, device_running_hint, devices_of, folder_of, listing, path_of,
        remedies,
    };

    /// A node as a backend publishes one: the name a link is written against,
    /// what a person reads, which way audio goes through it, and which backend
    /// it came out of.
    fn node(
        at: u32,
        name: &str,
        label: &str,
        class: &str,
        backend: api::AudioBackendKind,
    ) -> api::GraphNode {
        api::GraphNode {
            id: api::GlobalId::new(at),
            props: [
                ("node.name", name),
                ("node.description", label),
                ("media.class", class),
                (api::graph::BACKEND, backend.name()),
            ]
            .into_iter()
            .collect(),
        }
    }

    /// The same node with what the endpoint answered when it was asked: its
    /// engine rate, the periods it will take, and what livemix has it open at.
    fn reporting(
        mut node: api::GraphNode,
        rate: u32,
        periods: api::graph::Periods,
        granted: Option<(u32, u32)>,
    ) -> api::GraphNode {
        node.props.insert("audio.rate", rate.to_string());
        node.props.insert("audio.channels", "2");
        node.props
            .insert(api::graph::period::DEFAULT, periods.default.to_string());
        node.props.insert(
            api::graph::period::FUNDAMENTAL,
            periods.fundamental.to_string(),
        );
        node.props
            .insert(api::graph::period::MIN, periods.min.to_string());
        node.props
            .insert(api::graph::period::MAX, periods.max.to_string());

        if let Some((running, buffer)) = granted {
            node.props
                .insert(api::graph::period::RUNNING, running.to_string());
            node.props
                .insert(api::graph::period::BUFFER, buffer.to_string());
        }

        node
    }

    /// **Every device answers for itself, and the page reads each device's own
    /// answer.**
    #[test]
    fn each_devices_range_is_the_range_that_device_reported() {
        let mic = api::graph::Periods {
            default: 480,
            fundamental: 480,
            min: 480,
            max: 1440,
        };

        let interface = api::graph::Periods {
            default: 480,
            fundamental: 16,
            min: 144,
            max: 2048,
        };

        let nodes = [
            reporting(
                node(
                    1,
                    "{mic-guid}",
                    "Microphone",
                    "Audio/Source",
                    api::AudioBackendKind::Wasapi,
                ),
                44_100,
                mic,
                None,
            ),
            reporting(
                node(
                    2,
                    "{interface-guid}",
                    "Scarlett 2i2",
                    "Audio/Sink",
                    api::AudioBackendKind::Wasapi,
                ),
                48_000,
                interface,
                Some((144, 432)),
            ),
        ];

        let listed = devices_of(nodes.iter(), Some(api::AudioBackendKind::Wasapi));

        let read = |name: &str| {
            listed
                .iter()
                .find(|device| device.name == name)
                .expect("a device the picker listed")
        };

        let (mic_row, interface_row) = (read("{mic-guid}"), read("{interface-guid}"));

        assert_eq!(mic_row.periods, Some(mic));
        assert_eq!(interface_row.periods, Some(interface));

        assert_eq!(mic_row.rate, Some(44_100));
        assert_eq!(interface_row.rate, Some(48_000));

        assert_eq!(interface_row.running, Some(144));
        assert_eq!(mic_row.running, None);

        assert_eq!(interface_row.buffer, Some(432));
        assert_eq!(mic_row.buffer, None);
    }

    /// **A device that will not say is a device with no answer, not a device
    /// with somebody else's.** A machine older than `IAudioClient3` reports no
    /// periods at all, and the readings then have to come out blank rather than
    /// falling back to whatever the last device that *did* answer said.
    #[test]
    fn a_device_that_reported_nothing_reports_nothing() {
        let nodes = [node(
            1,
            "{guid}",
            "Line In",
            "Audio/Source",
            api::AudioBackendKind::Wasapi,
        )];

        let listed = devices_of(nodes.iter(), Some(api::AudioBackendKind::Wasapi));

        assert_eq!(listed[0].periods, None);
        assert_eq!(listed[0].running, None);
        assert_eq!(listed[0].buffer, None);
        assert_eq!(listed[0].rate, None);
        assert_eq!(listed[0].channels, None);
    }

    /// **The picker lists the devices livemix opens, and nothing else.** The
    /// graph model holds every node livemix can see — under PipeWire that is
    /// every application on the machine with a port — and a buffer size is only
    /// livemix's to set on the ones it opens itself.
    #[test]
    fn only_the_running_backends_devices_can_be_configured() {
        let nodes = [
            node(
                1,
                "{guid-b}",
                "Speakers",
                "Audio/Sink",
                api::AudioBackendKind::Wasapi,
            ),
            node(
                2,
                "alsa_output.x",
                "Line out",
                "Audio/Sink",
                api::AudioBackendKind::PipeWire,
            ),
            node(
                3,
                "{guid-a}",
                "Line In",
                "Audio/Source",
                api::AudioBackendKind::Wasapi,
            ),
        ];

        let listed = devices_of(nodes.iter(), Some(api::AudioBackendKind::Wasapi));

        assert_eq!(
            listed.iter().map(|d| d.label.as_str()).collect::<Vec<_>>(),
            ["Line In", "Speakers"]
        );

        assert!(devices_of(nodes.iter(), None).is_empty());
    }

    /// **A sound card is two devices with one name, and the list has to tell
    /// them apart.** Found by opening the page on a machine with four virtual
    /// cables on it: every one of them was listed twice, identically, and
    /// nothing on screen said which of the two a size would be set on.
    #[test]
    fn one_sound_card_is_two_devices_and_the_list_says_which() {
        let nodes = [
            node(
                1,
                "{render-guid}",
                "Line 1 (Virtual Audio Cable)",
                "Audio/Sink",
                api::AudioBackendKind::Wasapi,
            ),
            node(
                2,
                "{capture-guid}",
                "Line 1 (Virtual Audio Cable)",
                "Audio/Source",
                api::AudioBackendKind::Wasapi,
            ),
        ];

        let listed = devices_of(nodes.iter(), Some(api::AudioBackendKind::Wasapi));

        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].label, listed[1].label, "one name, two devices");

        let roles = listed.iter().map(|d| d.role).collect::<Vec<_>>();

        assert!(
            roles.contains(&Some(api::Role::Sink)) && roles.contains(&Some(api::Role::Source)),
            "the two are not told apart: {roles:?}"
        );
    }

    /// **Two devices with one name still come out in a stable order.** A machine
    /// with a pair of identical interfaces is the ordinary case this is about,
    /// and a list that swapped them between renders would move the row under
    /// somebody's pointer.
    #[test]
    fn devices_sharing_a_name_are_still_ordered() {
        let nodes = [
            node(
                1,
                "{guid-b}",
                "Scarlett 2i2",
                "Audio/Sink",
                api::AudioBackendKind::Wasapi,
            ),
            node(
                2,
                "{guid-a}",
                "Scarlett 2i2",
                "Audio/Sink",
                api::AudioBackendKind::Wasapi,
            ),
        ];

        let listed = devices_of(nodes.iter(), Some(api::AudioBackendKind::Wasapi));

        assert_eq!(listed[0].name, "{guid-a}");
        assert_eq!(listed[1].name, "{guid-b}");
    }

    /// **What livemix ships expecting still works.** Every control on the clock
    /// page is there for a graph whose size other clients can move, and the
    /// capability rewrite that taught the page about backends which have no such
    /// graph is exactly the change that could have turned them all off for the
    /// one that does.
    #[test]
    fn a_graph_keeps_both_of_its_remedies() {
        let graph = api::AudioBackendKind::PipeWire.capabilities().quantum;

        assert_eq!(remedies(graph, true, false), (true, true));

        assert_eq!(remedies(graph, true, true), (true, false));

        assert_eq!(remedies(graph, false, false), (true, false));
    }

    /// And a backend that opens its own devices has neither the problem nor the
    /// remedy, however writable the machine claims to be.
    #[test]
    fn a_backend_that_owns_its_devices_has_nothing_to_hold_or_apply() {
        for kind in [api::AudioBackendKind::Wasapi, api::AudioBackendKind::Null] {
            let control = kind.capabilities().quantum;

            for writable in [true, false] {
                assert_eq!(
                    remedies(control, writable, false),
                    (false, false),
                    "{kind} has no shared size to hold or apply"
                );
            }
        }
    }

    /// **The buffer section is named after what is running**, and all three
    /// namings have to be different or the enum buys nothing: a quantum the whole
    /// graph negotiates, a period per device livemix opens, and a clock with no
    /// device behind it are three different things to be reading about.
    #[test]
    fn the_buffer_section_is_named_by_its_backend() {
        let graph = Settings::section_title(api::QuantumControl::Negotiated);
        let device = Settings::section_title(api::QuantumControl::PerStream);
        let fixed = Settings::section_title(api::QuantumControl::Fixed);

        assert_ne!(graph, device);
        assert_ne!(device, fixed);
        assert_ne!(graph, fixed);
    }

    /// **And the tabs are not.** Naming the section is what the vocabulary is
    /// for; naming the *tab* after it made a rail that reshuffled its own words
    /// as a daemon came up, which is a page moving under the pointer of somebody
    /// on the way to it.
    #[test]
    fn every_tab_reads_the_same_whatever_is_running() {
        let labels = SettingsTab::ALL.map(SettingsTab::label);

        for (at, label) in labels.iter().enumerate() {
            assert!(
                !labels[at + 1..].contains(label),
                "{label} names two tabs, so one of them cannot be told from the other"
            );
        }

        for control in [
            api::QuantumControl::Negotiated,
            api::QuantumControl::PerStream,
            api::QuantumControl::Fixed,
        ] {
            let section = Settings::section_title(control);

            assert!(
                !labels.contains(&section),
                "the {section} section is also a tab"
            );
        }
    }

    /// A device that counts in 32s over the range a laptop's built-in output
    /// reports, which is the shape the rounding hint was written for.
    fn counting_in(fundamental: u32) -> api::graph::Periods {
        api::graph::Periods {
            default: 480,
            fundamental,
            min: 128,
            max: 480,
        }
    }

    /// **A size on the unit was never rounded, so nothing may say it was.**
    /// Asking a device that counts in 32s for 288 frames and being told "this
    /// device counts in multiples of 32, so a size that is not one is rounded
    /// down" is the page explaining a rounding that did not happen — 288 is a
    /// multiple of 32, and it is exactly what the device would be given.
    #[test]
    fn a_size_the_device_takes_is_never_reported_as_rounded() {
        let periods = counting_in(32);

        assert_eq!(device_running_hint(288, 288, Some(periods)), None);

        assert_eq!(
            device_running_hint(288, 256, Some(periods)),
            Some("clock-device-refused")
        );
    }

    /// **And a size off the unit is a rounding, which is the sentence that
    /// helps.** The device would be given the multiple below, so the page says
    /// which one and why.
    #[test]
    fn a_size_off_the_unit_is_reported_as_the_rounding_it_is() {
        let periods = counting_in(128);

        assert_eq!(
            device_running_hint(288, 256, Some(periods)),
            Some("clock-rounded")
        );

        assert_eq!(
            device_running_hint(288, 256, None),
            Some("clock-device-refused")
        );
    }

    /// **A size outside the range is said once**, by the row above this one,
    /// which also says what livemix does about it. Said twice it read as two
    /// faults, the second of them describing a rounding that is really a clamp.
    #[test]
    fn a_size_outside_the_range_is_left_to_the_row_that_says_so() {
        let periods = counting_in(32);

        assert_eq!(device_running_hint(4096, 480, Some(periods)), None);
        assert_eq!(device_running_hint(64, 128, Some(periods)), None);
    }

    #[test]
    fn a_listing_names_folders_by_their_paths_on_the_desk() {
        let response = api::ListFoldersResponse {
            folder: "home/me".to_owned(),
            path: "/home/me".to_owned(),
            folders: vec!["home/me/Music".to_owned(), "home/me/.config".to_owned()],
            places: vec![api::FolderPlace {
                kind: api::PlaceKind::Home,
                folder: "home/me".to_owned(),
            }],
            refusal: None,
        };

        let listing = listing(response, "unreadable").unwrap();

        assert_eq!(listing.path, "/home/me");
        assert_eq!(listing.parent.as_deref(), Some("/home"));
        assert_eq!(listing.separator, "/");
        assert_eq!(
            listing
                .entries
                .iter()
                .map(|e| e.name.as_str())
                .collect::<Vec<_>>(),
            ["Music", ".config"]
        );
        assert!(
            listing
                .entries
                .iter()
                .all(|e| e.kind == sockel::EntryKind::Directory)
        );
        assert_eq!(listing.places.len(), 1);
        assert_eq!(listing.places[0].kind, sockel::PlaceKind::Home);
        assert_eq!(listing.places[0].path, "/home/me");
        assert_eq!(folder_of(&listing.places[0].path), "home/me");
    }

    #[test]
    fn the_top_of_the_desk_has_no_parent() {
        let response = api::ListFoldersResponse {
            path: "/".to_owned(),
            folders: vec!["home".to_owned()],
            ..Default::default()
        };

        let listing = listing(response, "unreadable").unwrap();

        assert_eq!(listing.parent, None);
        assert_eq!(folder_of(&format!("{}{}", listing.path, "home")), "home");
    }

    #[test]
    fn a_windows_listing_uses_backslashes() {
        let response = api::ListFoldersResponse {
            folder: "C:/Users".to_owned(),
            path: "C:\\Users".to_owned(),
            folders: vec!["C:/Users/me".to_owned()],
            ..Default::default()
        };

        let listing = listing(response, "unreadable").unwrap();

        assert_eq!(listing.separator, "\\");
        assert_eq!(listing.parent.as_deref(), Some("C:\\"));
        assert_eq!(path_of("", true), "");
        assert_eq!(folder_of("C:\\Users\\me"), "C:/Users/me");
    }

    #[test]
    fn an_unreadable_folder_is_an_error() {
        let response = api::ListFoldersResponse {
            path: "/root".to_owned(),
            refusal: Some(api::ListFoldersRefusal::Unreadable),
            ..Default::default()
        };

        assert_eq!(
            listing(response, "unreadable"),
            Err("unreadable".to_owned())
        );
    }
}
