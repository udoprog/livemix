//! The settings window: everything about livemix that is a setting rather than
//! a mix.

use std::mem;
use std::rc::Rc;

use api::{Direction, GraphConfig, Insertion, SoloConfig, SoloMode, SoloRouting};
use musli::{Decode, Encode};
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;

/// The port livemix offers to take datagrams on when somebody turns them on.
const DATAGRAM_PORT: u16 = 8141;

/// The depths the page offers, which is not every number it could hold.
const JITTER_DEPTHS: [u32; 4] = [0, 2, 4, 8];

use crate::Global;
use crate::components::ballistics::{Attack, PeakHold, Release};
use crate::components::clock::{BufferSizes, frames, hz, latency_ms, limits};
use crate::components::meter::{Headroom, MeterConfig, Silence};
use crate::components::mix_view::MixView;
use crate::components::{
    AddressMenu, AnalyzerConfig, AnalyzerRange, AnalyzerScheme, AnalyzerSettings, Choice, Confirm,
    Note, NumberField, Select, Switch, TapSelect, TextInput, form, include_current,
};
use wasm_bindgen::JsValue;

use crate::l10n::{L10n, args};
use crate::state::GlobalAutostart;
use crate::state::Listener;
use crate::theme::{Theme, ThemeConfig};
use crate::ui::{Help, SizeWatch};

/// Which page of the settings window is showing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) enum SettingsTab {
    #[default]
    Meters,
    Analyzer,
    Audio,
    Solo,
    Startup,
    Server,
    Tracks,
    /// The takes the reaping pass has set aside. Its own page rather than a
    /// block on the tracks page: it is a list that manages something, it is
    /// read while somebody is working out where a recording went, and the
    /// tracks page is about where takes are *written*.
    RetiredTakes,
    Layout,
    Network,
}

impl SettingsTab {
    const ALL: [Self; 10] = [
        Self::Meters,
        // Beside the meters: both are about how a level is *read*, and the one
        // answer they share — the headroom — is on the page above.
        Self::Analyzer,
        Self::Solo,
        Self::Audio,
        // Beside the audio page: both are about what livemix does with the
        // machine it is running on rather than with the mix.
        Self::Tracks,
        // And directly under it, being about the same directory read from the
        // other end: what is in it that nothing plays any more.
        Self::RetiredTakes,
        // Beside startup rather than the clock: both are about how this server is
        // reached and run rather than what it does to audio.
        Self::Server,
        // And beside it: one is where this machine listens and the other what it
        // dials.
        Self::Network,
        Self::Startup,
        Self::Layout,
    ];

    /// The message this page is named by. A key rather than the name itself:
    /// it is read off a tab in whatever language the surface is in.
    fn label(self) -> &'static str {
        match self {
            Self::Meters => "meters-title",
            Self::Analyzer => "analyzer-title",
            Self::Solo => "solo-title",
            Self::Audio => "audio-title",
            Self::Startup => "startup-title",
            Self::Server => "server-title",
            Self::Network => "network-title",
            Self::Tracks => "tracks-title",
            Self::RetiredTakes => "retired-title",
            Self::Layout => "layout-title",
        }
    }

    /// What a browser test presses this tab by.
    fn test_name(self) -> &'static str {
        match self {
            Self::Meters => "meters",
            Self::Analyzer => "analyzer",
            Self::Solo => "solo",
            Self::Audio => "audio",
            Self::Startup => "startup",
            Self::Server => "server",
            Self::Network => "network",
            Self::Tracks => "tracks",
            Self::RetiredTakes => "retired",
            Self::Layout => "layout",
        }
    }

    /// The same icon the page's subject wears elsewhere, so a tab is
    /// recognizable from whatever led here.
    fn icon(self) -> &'static str {
        match self {
            Self::Meters => "adjustments-vertical",
            // The analyzer window's own picture, so a tab is recognizable from
            // the plot it is about.
            Self::Analyzer => "chart-bar",
            Self::Solo => "speaker-wave",
            // The stack livemix runs on, the same picture the DSP panel wears. It
            // leads the page and the buffers under it are what it decides, so the
            // tab wears its picture rather than the clock's.
            Self::Audio => "cpu-chip",
            Self::Startup => "power",
            Self::Server => "globe-alt",
            // Two of something joined, against the server page's globe.
            Self::Network => "link",
            // The glyph a MIDI strip wears on the desk, so the page and the
            // channels it is about are recognizable as one subject.
            // The same picture the tracks window wears, so a tab is
            // recognizable from whatever led here.
            Self::Tracks => "film",
            // The bin, which is the one thing on the rail that is about
            // something already gone.
            Self::RetiredTakes => "trash",
            Self::Layout => "rectangle-group",
        }
    }
}

/// How narrow the window has to get before the rail goes on top. A page here is
/// paragraphs of explanation, and what is left of one squeezed in beside a rail
/// cannot be read at all, which is worse than a row of tabs costing the page a
/// little of its height.
const NARROW_BELOW: f64 = 30.0 * 16.0;

pub(crate) enum Msg {
    Changed,
    SetL10n(L10n),
    SetMixView(MixView),
    SetTheme(Theme),
    SetNarrow(bool),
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
    SetSoloIgnoresMute(bool),
    SetSoloMode(SoloMode),
    SetSoloDim(i32),
    SetSoloExclusive(bool),
    SetSoloLevel(i32),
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
    SetBackend(Option<api::AudioBackendKind>),
    Force,
    SetAutostart(bool),
    SetHost(String),
    HostMenu(bool),
    SetPort(Option<u16>),
    ClearBind,
    SetTracksDirectory(String),
    SetZoomFocus(api::ZoomFocus),
    SetReturnOnStop(bool),
    ApplyRestart,
    SetSatellite(bool),
    OpenLogs,
    ResetLayout,
    /// The set-aside takes came back from the server; see `retired_page`.
    RetiredTakes(Rc<Vec<api::RetiredTake>>, Rc<str>),
    /// Arm removing one for good, or all of them. `None` disarms.
    ArmRemoveRetired(Option<RetiredTarget>),
    RemoveRetired(RetiredTarget),
}

/// Which of the set-aside takes a removal is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RetiredTarget {
    One(String),
    All,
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
    pub(crate) ontab: Callback<SettingsTab>,
    pub(crate) onresetlayout: Callback<()>,
}

pub(crate) struct Settings {
    global: Global,
    _global_handle: ContextHandle<Global>,
    _clock: Listener<()>,
    _autostart: Listener<()>,
    _server: Listener<()>,
    _peers: Listener<()>,
    _ports: Listener<crate::state::Change<api::PortId>>,
    _graph: Listener<()>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    view: MixView,
    _view_handle: ContextHandle<MixView>,
    sizes_open: bool,
    sizes_anchor: NodeRef,
    device: String,
    device_sizes_open: bool,
    device_sizes_anchor: NodeRef,
    root: NodeRef,
    width: SizeWatch,
    narrow: bool,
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
    /// The set-aside takes as the server last answered, and where it keeps
    /// them. `None` until the page has asked, which is what tells "none of
    /// them" from "not asked yet".
    retired: Option<Rc<Vec<api::RetiredTake>>>,
    retired_directory: Rc<str>,
    confirm_retired: Option<RetiredTarget>,
    retired_anchor: NodeRef,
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
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        let _clock = global.on_clock(ctx.link().callback(|()| Msg::Changed));
        let _autostart = global.on_autostart(ctx.link().callback(|()| Msg::Changed));
        // The addresses this machine has, which move when a cable is plugged in
        // or a tunnel comes up, and where the server actually ended up.
        let _server = global.on_server(ctx.link().callback(|()| Msg::Changed));
        let _peers = global.on_peers(ctx.link().callback(|()| Msg::Changed));
        // What the joined machines are sharing, which moves when one of them is
        // edited or when a link comes up or goes.
        // The solo page lists which output ports are monitors, so it follows
        // the ports as well as the setting it edits.
        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        // The devices under the clock page: what each endpoint will take and what
        // it was granted both move without anything else here moving.
        let _graph = global.on_graph(ctx.link().callback(|()| Msg::Changed));

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        let (view, _view_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetMixView))
            .expect_throw("missing mix view");

        Self {
            global,
            _global_handle,
            _clock,
            _autostart,
            _server,
            _peers,
            _ports,
            _graph,
            l10n,
            _l10n_handle,
            view,
            _view_handle,
            sizes_open: false,
            sizes_anchor: NodeRef::default(),
            // Whatever the press that opened this window named, and nothing where
            // nobody named one. See `Props::device`.
            device: ctx.props().device.as_deref().unwrap_or_default().to_owned(),
            device_sizes_open: false,
            device_sizes_anchor: NodeRef::default(),
            root: NodeRef::default(),
            width: SizeWatch::new(),
            narrow: false,
            host_menu: false,
            host_anchor: NodeRef::default(),
            datagram_host_menu: false,
            datagram_host_anchor: NodeRef::default(),
            datagram_port: None,
            restarting: None,
            peer_draft: PeerDraft::default(),
            peer_adding: false,
            confirm_peer: None,
            retired: None,
            retired_directory: Rc::from(""),
            confirm_retired: None,
            retired_anchor: NodeRef::default(),
            peer_anchor: NodeRef::default(),
        }
    }

    /// **A press that named a device is adopted; a press that named none is
    /// not.** The aim outlives the press that made it (the window manager keeps
    /// it so the two cannot disagree), so it arrives again on every later
    /// render — and adopting it each time would drag the picker back to that
    /// endpoint every time anything else on the page moved. What is compared is
    /// therefore the *change*, exactly as the inspector compares its `reveal`.
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        // Leaving the page forgets what it read, so coming back reads the
        // directory again rather than drawing what was true last time.
        if ctx.props().tab != old.tab && !matches!(ctx.props().tab, SettingsTab::RetiredTakes) {
            self.retired = None;
            self.confirm_retired = None;
        }

        if ctx.props().device != old.device
            && let Some(device) = ctx.props().device.as_deref()
        {
            self.device = device.to_owned();

            // A menu standing open over a row that is now about another device
            // would be a press landing somewhere nobody aimed it; the same rule
            // `Msg::PickDevice` keeps.
            self.device_sizes_open = false;
        }

        true
    }

    fn rendered(&mut self, ctx: &Context<Self>, first: bool) {
        self.width.observe(
            &self.root,
            NARROW_BELOW,
            ctx.link().callback(Msg::SetNarrow),
        );

        // **Asked for on arrival, and only on arrival.** The set-aside takes
        // are read off the disk each time, so asking on every render would be a
        // directory walk per redraw of a window that redraws on the clock.
        // `self.retired` being unset is what says the page has not asked yet,
        // and a removal clears it again by asking directly.
        if matches!(ctx.props().tab, SettingsTab::RetiredTakes) && (first || self.retired.is_none())
        {
            self.ask_retired(ctx);
        }
    }

    fn destroy(&mut self, _: &Context<Self>) {
        self.width.disconnect();
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        let props = ctx.props();

        match msg {
            Msg::Changed => true,
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::SetMixView(view) => {
                self.view = view;
                true
            }
            Msg::SetTheme(theme) => self.store_theme(ctx, ThemeConfig { theme }),
            Msg::SetNarrow(narrow) => {
                if self.narrow == narrow {
                    return false;
                }

                self.narrow = narrow;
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
            Msg::SetSoloIgnoresMute(ignores_mute) => self.store_solo(
                ctx,
                SoloConfig {
                    ignores_mute,
                    ..props.solo
                },
            ),
            Msg::SetSoloMode(mode) => self.store_solo(ctx, SoloConfig { mode, ..props.solo }),
            Msg::SetSoloDim(db) => self.store_solo(
                ctx,
                SoloConfig {
                    dim_db: dim_from_knob(db),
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
                // Picking closes the menu, including picking what was already
                // chosen.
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

                // A menu standing open over a row that is now about another
                // device would be a press landing somewhere nobody aimed it.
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
                // Picking closes the menu, exactly as the desk's own size does.
                let redraw = mem::take(&mut self.device_sizes_open);

                if self.device.is_empty() {
                    return redraw;
                }

                // Read, changed and written whole: one row holds every device's
                // answer.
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
            Msg::SetBackend(backend) => self.store_graph(
                ctx,
                GraphConfig {
                    backend,
                    ..props.graph
                },
            ),
            // Read out of the props rather than carried on the message: Apply means
            // the clock as it is currently selected.
            Msg::Force => {
                let graph = props.graph;
                self.global.force_clock(graph.quantum, graph.rate);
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
                // An emptied field is not an address to store, so the setting stays
                // where it was.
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
            Msg::SetTracksDirectory(directory) => {
                let directory = directory.trim();

                // Empty is the choice being given up, so what livemix picks for
                // itself stands again.
                let next = api::TracksConfig {
                    directory: (!directory.is_empty()).then(|| std::path::PathBuf::from(directory)),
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
                // Switching it back on returns to whatever port was last set
                // rather than to the default, so that somebody who set a port,
                // turned this off and turned it on again does not have to set
                // the number a second time. The stored config says `None` while
                // it is off and so cannot hold it, which is why the page does.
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
                // An emptied field is every interface rather than nothing, which is
                // the default this setting exists to move off.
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
                // Only while it is on: the field is disabled when it is off, so
                // a message arriving then is not a person typing.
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
            // Cleared on the way out, so adding two peers does not have the second
            // editing the first's key.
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

                // Emptied on the way out as well as in: a row abandoned half-typed
                // is not one anybody wants back.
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

                // The rest of the row untouched: they are two settings that happen
                // to share one.
                self.store_server(
                    ctx,
                    api::ServerConfig {
                        satellite,
                        ..ctx.props().server.clone()
                    },
                );

                true
            }
            Msg::ClearBind => {
                self.host_menu = false;
                // The address alone: clearing it must not turn a satellite back into
                // a mixer.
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
                // Started before the request, so this page never sits on a dead
                // socket with nothing watching for the new address.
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
            Msg::ResetLayout => {
                props.onresetlayout.emit(());
                false
            }
            Msg::RetiredTakes(takes, directory) => {
                self.retired = Some(takes);
                self.retired_directory = directory;
                true
            }
            Msg::ArmRemoveRetired(target) => {
                self.confirm_retired = target;
                true
            }
            // **Asked for again rather than struck out of what is held.** The
            // list is read while somebody is working out where a recording
            // went, so it answers with the directory as it now is and never
            // with this browser's idea of it.
            Msg::RemoveRetired(target) => {
                match &target {
                    RetiredTarget::One(file) => self.global.remove_retired_take(file.clone()),
                    RetiredTarget::All => self.global.remove_retired_takes(),
                }

                self.confirm_retired = None;
                self.ask_retired(ctx);
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let current = ctx.props().tab;
        let link = ctx.link();

        let tabs = SettingsTab::ALL.into_iter().map(move |tab| {
            let active = tab == current;
            let onclick = link.callback(move |_: MouseEvent| Msg::Pick(tab));

            html! {
                <li>
                    <button
                        type="button"
                        class={classes!("tab", active.then_some("active"))}
                        aria-pressed={active.to_string()}
                        data-test={format!("settings-tab-{}", tab.test_name())}
                        {onclick}
                    >
                        <span class={classes!("icon", tab.icon())} aria-hidden="true" />
                        <span class="tab-text">{self.l10n.text(tab.label())}</span>
                    </button>
                </li>
            }
        });

        let page = match current {
            SettingsTab::Meters => self.meters_page(ctx),
            SettingsTab::Analyzer => self.analyzer_page(ctx),
            SettingsTab::Audio => self.audio_page(ctx),
            SettingsTab::Solo => self.solo_page(ctx),
            SettingsTab::Startup => self.startup_page(ctx),
            SettingsTab::Server => self.server_page(ctx),
            SettingsTab::Network => self.network_page(ctx),
            SettingsTab::Tracks => self.tracks_page(ctx),
            SettingsTab::RetiredTakes => self.retired_page(ctx),
            SettingsTab::Layout => self.layout_page(ctx),
        };

        html! {
            <div
                class={classes!("settings-window", self.narrow.then_some("settings-narrow"))}
                ref={self.root.clone()}
            >
                <ol class="settings-tabs">{ for tabs }</ol>
                <div class="settings-page">{page}</div>
            </div>
        }
    }
}

impl Settings {
    /// How every meter on the surface moves. One stored value, which every
    /// meter follows at once: that is the point of it being here rather than
    /// on each strip.
    fn meters_page(&self, ctx: &Context<Self>) -> Html {
        let config = ctx.props().meters;
        let link = ctx.link();
        let fresh = MeterConfig::default();

        html! {
            <div class="form">
                <span class="form-hint">{self.l10n.text("meters-global-hint")}</span>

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

                // The two answers that are values rather than words; see
                // `Headroom::label`.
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

        // The same component the analyzer itself draws. Only the ballistics differ:
        // this page edits the defaults a fresh analyzer opens at, where the panel
        // edits the window it is in.
        html! {
            <div class="form">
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
            true => self.l10n.text(key),
            false => self.l10n.text(&format!("{key}-device")),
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

        // A not-yet rather than a machine with none: the burst carrying the backends
        // is the one that carries the clock.
        if clock.backends.is_empty() {
            return html! {
                <div class="form">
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
                    self.l10n.text(&format!("clock-backend-{}", kind.name())),
                    wanted == Some(kind),
                    link.callback(move |()| Msg::SetBackend(Some(kind))),
                )
            })
            .collect::<Html>();

        // Said only when it is the answer: wanted and running disagreeing is the
        // whole reason the stored value is never rewritten.
        let mismatch = wanted
            .filter(|&kind| clock.backend != Some(kind))
            .map(|kind| {
                let availability = clock
                    .backends
                    .iter()
                    .find(|status| status.kind == kind)
                    .map(|status| &status.availability);

                // Absent and merely-not-running read differently on purpose: one
                // is worth waiting for and the other is not.
                let key = match availability {
                    Some(api::Availability::Absent) => "clock-backend-absent",
                    _ => "clock-backend-unavailable",
                };

                let args = crate::l10n::args([("backend", kind.title())]);

                html! {
                    <Note
                        text={self.l10n.msg(key, &args)}
                        detail={self.l10n.msg(&format!("{key}-detail"), &args)}
                    />
                }
            });

        html! {
            <div class="form">
                <Note
                    text={self.l10n.text("backend-hint")}
                    detail={self.l10n.text("backend-hint-detail")}
                />

                {self.setting(
                    "clock-backend",
                    "clock-backend-hint",
                    html! { <div class="segmented-table">{choices}</div> },
                    Some(link.callback(|()| Msg::SetBackend(GraphConfig::default().backend))),
                )}

                {self.reading("clock-backend-state", match clock.backend {
                    Some(kind) => self.l10n.text(&format!("clock-backend-{}", kind.name())),
                    None => self.l10n.text("clock-backend-none"),
                })}

                {mismatch}

                {self.buffers(ctx, &clock)}

                // livemix's own thread rather than the stack's, and last for that
                // reason. Asked whichever backend is running, the null one included.
                {self.realtime_setting(ctx, &clock)}
            </div>
        }
    }

    /// What the running backend's buffers are doing, and what livemix asks of
    /// them.
    fn buffers(&self, ctx: &Context<Self>, clock: &api::GraphClockEvent) -> Html {
        let config = ctx.props().graph;
        let link = ctx.link();

        let control = Self::quantum_control(clock);
        let shared_graph = control.is_shared();

        let heading = html! {
            <>
                <div class="form-rule" />
                <span class="form-heading">
                    {self.l10n.text(Self::section_title(control))}
                </span>
            </>
        };

        // A backend with no device to ask has no section here, only an explanation:
        // every reading below would say "not known yet" for ever, which reads as a
        // failure rather than as nothing to know.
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

        // What the desk is running under either backend: the cycle, the rate and
        // the negotiated format, all read off what the last cycle actually saw
        // rather than off any one device. The rows under them are a graph's alone —
        // a backend that opens its own devices has each of them per endpoint, so
        // they are read on the device below, off that
        // device's own row. Printed here they were one endpoint's numbers —
        // whichever the cycle happened to be paced by, chosen without anybody
        // being asked — standing in for every device's.
        let readings = html! {
            <>
                {self.named_reading(self.word("clock-quantum", shared_graph),
                    frames(&self.l10n, clock.quantum, clock.rate))}
                {self.reading("clock-rate", hz(&self.l10n, clock.rate))}
                {self.reading("clock-format", clock.format.clone().map_or_else(
                    || self.l10n.text("clock-unknown"),
                    AttrValue::from,
                ))}

                if shared_graph {
                    <>
                        {self.reading("clock-forced", match clock.forced_quantum {
                            Some(quantum) => frames(&self.l10n, Some(quantum), clock.rate),
                            None => self.l10n.text("clock-not-forced"),
                        })}
                        {self.reading("clock-forced-rate", match clock.forced_rate {
                            Some(rate) => hz(&self.l10n, Some(rate)),
                            None => self.l10n.text("clock-not-forced"),
                        })}
                        {self.reading("clock-default-quantum",
                            frames(&self.l10n, clock.default_quantum, clock.rate))}
                        {self.reading("clock-default-rate", hz(&self.l10n, clock.default_rate))}
                        {self.reading("clock-limits", limits(&self.l10n, clock))}
                    </>
                }

                // What the clock reports, closed off from what livemix asks below: a
                // wanted size that has not been applied must not read as in force.
                <div class="form-rule" />
            </>
        };

        let sizes_open = self.sizes_open;

        let sizes = sizes_open.then(|| {
            html! {
                <BufferSizes
                    anchor={self.sizes_anchor.clone()}
                    quantum={config.quantum}
                    rate={clock.rate}
                    // No periods, because the desk's size is nobody's device's: on a
                    // graph any number in the window is one the daemon takes, and
                    // otherwise the cycle is livemix's own block size. A device's
                    // list is narrowed on its own row below.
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
            None => self.l10n.text("clock-auto"),
        };

        let wanted = config.quantum;

        // Every dead control says why it is dead, next to itself. Held apart
        // because they are different answers: one is "not yet" and the other "not
        // here", and only the first is worth waiting on.
        let backend = clock
            .backend
            .map(|kind| kind.title())
            .unwrap_or_default()
            .to_owned();

        // The line, and the paragraph behind the mark. The detail key is the line's
        // own with `-detail` on the end; see `components::Note`.
        let why = |key: &str| {
            let args = args([("backend", backend.clone())]);

            html! {
                <Note
                    text={self.l10n.msg(key, &args)}
                    detail={self.l10n.msg(&format!("{key}-detail"), &args)}
                />
            }
        };

        // One rule, said once and checked without a browser. See `remedies`.
        let (can_enforce, can_apply) =
            remedies(control, clock.writable, clock.forced_quantum == wanted);

        let enforce_why = (!can_enforce).then(|| why("clock-enforce-unavailable"));

        let apply_why = match (shared_graph, clock.writable) {
            (false, _) => Some(why("clock-apply-unavailable")),
            // The daemon's settings object is not bound, which may come back on its
            // own.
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

                // Which backend is running decides what the size is, and the two
                // answers have nothing in common: one warns that a force outlives
                // livemix, the other that only livemix is affected.
                {{
                    let (key, args) = match clock.backend {
                        // Nothing running yet, said plainly rather than dressed as
                        // the graph's answer.
                        // The pending line names no backend, since naming one is
                        // the whole of what it is waiting for.
                        None => ("clock-backend-pending-hint", args([("backend", "")])),
                        Some(kind) => (
                            if shared_graph { "clock-global-hint" } else { "clock-own-hint" },
                            args([("backend", kind.title())]),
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

                // Hand-rolled rather than through `setting`: the hint is computed
                // from the wanted quantum rather than being one fixed string. The
                // reset is the same gesture — back to no opinion.
                <div
                    class="form-field"
                    title={self.l10n.text("settings-reset-hint")}
                    ondblclick={link.callback(|event: MouseEvent| {
                        event.prevent_default();
                        Msg::SetQuantum(GraphConfig::default().quantum)
                    })}
                >
                    <label class="form-label">
                        {self.l10n.text("clock-wanted")}
                        <Help text={self.wanted_hint(wanted, clock.rate, shared_graph)} />
                    </label>
                    <button
                        ref={self.sizes_anchor.clone()}
                        type="button"
                        class="btn value-select fill"
                        aria-haspopup="menu"
                        aria-expanded={sizes_open.to_string()}
                        data-test="clock-size"
                        onclick={link.callback(move |_: MouseEvent| Msg::ToggleSizes(!sizes_open))}
                    >
                        <span class="fill">{size_label}</span>
                        <span class="icon chevron-down" />
                    </button>
                    {sizes}
                </div>

                // Only where the size is one thing the machine agrees on: whether a
                // size is reachable is a device's answer under a backend that opens
                // its own, so it is said beside that device. See
                // `device_out_of_range` and `device_running`.
                if shared_graph {
                    {self.out_of_range(wanted, clock)}
                }

                // Beside the size, being one question asked twice: a size is frames
                // and only a rate turns it into a time.
                {self.rate_setting(ctx, config.rate)}
                {self.rate_refused(config.rate, clock, shared_graph)}

                // Nothing to hold it against where the size is livemix's alone:
                // enforcing is a remedy for a graph other clients can move.
                {self.setting(
                    "clock-enforce",
                    "clock-enforce-hint",
                    html! {
                        <Switch
                            on={config.enforce}
                            onchange={link.callback(Msg::SetEnforce)}
                            test="clock-enforce"
                            disabled={!can_enforce}
                        />
                    },
                    Some(link.callback(|()| Msg::SetEnforce(GraphConfig::default().enforce))),
                )}

                {enforce_why}

                <div class="form-field">
                    // One action, always "make the graph match what is selected",
                    // `Auto` included. Nothing to write when the graph is already
                    // where it is wanted.
                    <button
                        type="button"
                        class="btn"
                        disabled={!can_apply}
                        title={self.l10n.text("clock-apply-hint")}
                        onclick={link.callback(|_: MouseEvent| Msg::Force)}
                    >
                        {self.l10n.text("clock-apply")}
                    </button>

                    {apply_why}
                </div>

                // The devices, under everything that is the desk's. Only on a backend
                // that opens its own: a graph has one quantum for the machine.
                if !shared_graph {
                    {self.device_setting(ctx, clock)}
                }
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
                <div class="form-rule" />

                {self.setting(
                    "clock-realtime",
                    "clock-realtime-hint",
                    self.switch(
                        "clock-realtime",
                        asking,
                        link.callback(|on| Msg::SetRealtime(Some(on))),
                    ),
                    Some(link.callback(|()| Msg::SetRealtime(GraphConfig::default().realtime))),
                )}

                // What was actually granted, which on a machine with no realtime to
                // give is not what was asked. Below the switch, being its answer.
                {self.reading("clock-realtime-state", self.l10n.text(match clock.realtime {
                    api::Realtime::Normal => "clock-realtime-normal",
                    api::Realtime::Direct => "clock-realtime-direct",
                    api::Realtime::Rtkit => "clock-realtime-rtkit",
                    api::Realtime::ProAudio => "clock-realtime-pro-audio",
                    api::Realtime::Denied => "clock-realtime-denied",
                }))}

                // Said only when it is the answer, and it is the one state here
                // nobody can do anything about from inside livemix.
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

        // A platform livemix cannot install itself into gets an explanation instead
        // of a dead switch.
        if !autostart.supported {
            return html! {
                <div class="banner">
                    {self.l10n.text("startup-unsupported")}
                    <Help text={self.l10n.text("startup-unsupported-detail")} />
                </div>
            };
        }

        html! {
            <div class="form">
                <Note
                    text={self.l10n.text("startup-hint")}
                    detail={self.l10n.text("startup-hint-detail")}
                />

                {self.field(
                    "startup-enabled",
                    "startup-enabled-hint",
                    self.switch(
                        "startup-enabled",
                        autostart.enabled,
                        link.callback(Msg::SetAutostart),
                    ),
                )}
            </div>
        }
    }

    /// Where livemix listens, which is the one setting it cannot apply to
    /// itself while it runs.
    fn network_page(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let peers = self.peers();

        // What this machine answers with. Absent only between a fresh database and
        // the write that seeds one, which nobody will see. See
        // `livemix::shared::peer`.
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
                <div class="form-reading-row">
                    // Monospace and shown in full: this is read off one screen and
                    // typed into another.
                    <span class="form-reading" data-test="peers-own-key">{key.clone()}</span>
                    <button
                        type="button"
                        class="btn"
                        data-test="peers-copy-key"
                        disabled={key.is_empty()}
                        onclick={link.callback(move |_: MouseEvent| Msg::CopyPeerKey)}
                    >
                        <span class="icon clipboard" aria-hidden="true" />
                        <span>{self.l10n.text("peers-copy-key")}</span>
                    </button>
                </div>
            },
        );

        // The fast path is switched on where datagrams are received: that end binds
        // the socket and opens the firewall, so it decides. A port rather than a
        // switch, because a firewall rule wants a number.
        let udp_on = mine.datagrams.is_some();

        // Asked for and not bound: the socket is opened when the setting is, so an
        // address this machine does not have stops datagrams and the page would
        // otherwise look like one that is working. Said only when the server
        // reports nothing bound, since the two numbers differ for the moment a
        // move takes.
        let unbound = udp_on && self.global.server().borrow().datagrams.is_none();

        let datagrams = {
            let toggle = link.callback(move |_: MouseEvent| Msg::SetDatagrams(!udp_on));

            self.field(
                "peers-udp",
                "peers-udp-hint",
                html! {
                    <div class="form-reading-row">
                        <button
                            type="button"
                            class="btn"
                            data-test="peers-udp"
                            aria-pressed={udp_on.to_string()}
                            onclick={toggle}
                        >
                            {self.l10n.text("peers-udp")}
                        </button>
                    </div>
                },
            )
        };

        // A field rather than a reading: it is what somebody opens in a firewall,
        // and a machine with 8141 already spoken for has to be able to say so.
        // Shown greyed while off rather than gone, or it could not be found again.
        let datagram_port = {
            // Whatever is set, or the port that would be taken if this were switched
            // on, which is what the disabled field shows.
            let showing = mine
                .datagrams
                .or(self.datagram_port)
                .unwrap_or(DATAGRAM_PORT);

            let onport = link.callback(move |e: Event| {
                let input: HtmlInputElement = e.target_unchecked_into();
                // Something that is not a port leaves it where it was: there is
                // nowhere here to say no.
                let port = input.value().trim().parse::<u16>().unwrap_or(showing);
                Msg::SetDatagramPort(port)
            });

            self.field(
                "peers-udp-port",
                "peers-udp-port-hint",
                html! {
                    <input
                        class="input-text input-short"
                        type="number"
                        min="1"
                        max="65535"
                        data-test="peers-udp-port"
                        disabled={!udp_on}
                        value={showing.to_string()}
                        onchange={onport}
                    />
                },
            )
        };

        // Beside the port, and picked from the menu the Address page picks from:
        // one question, so one shape of control.
        let datagram_host = {
            // Every interface unless somebody pinned one, which is what the
            // stored `None` means and what the menu draws as picked.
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
                        <button
                            ref={self.datagram_host_anchor.clone()}
                            type="button"
                            class="btn"
                            data-test="peers-udp-host"
                            disabled={!udp_on}
                            onclick={link.callback(|_: MouseEvent| Msg::DatagramHostMenu(true))}
                        >
                            <span class="icon globe-alt" aria-hidden="true" />
                            <span class="form-reading">{host}</span>
                        </button>
                        {menu}
                    </>
                },
            )
        };

        // Beside the port, because it is only worth setting where datagrams
        // are: nothing arrives out of order on the control socket, so a buffer
        // there would hold nothing and cost the holding.
        //
        // Disabled where they are not, rather than taken off the page. It used
        // to be hidden, which made turning UDP on grow a row underneath it —
        // a page that rearranges itself as you use it, and a setting nobody
        // knew was coming. Greyed, it says what it is and that it is waiting on
        // the switch above.
        let jitter = {
            let depth = mine.jitter;

            self.field(
                "peers-jitter",
                "peers-jitter-hint",
                html! {
                    <div class="form-reading-row">
                        {for JITTER_DEPTHS.iter().map(|&which| {
                            let set = link.callback(move |_: MouseEvent| Msg::SetJitter(which));

                            html! {
                                <button
                                    type="button"
                                    class="btn"
                                    data-test={format!("peers-jitter-{which}")}
                                    aria-pressed={(depth == which).to_string()}
                                    disabled={!udp_on}
                                    onclick={set}
                                >
                                    {match which {
                                        0 => self.l10n.text("peers-jitter-none"),
                                        which => AttrValue::from(which.to_string()),
                                    }}
                                </button>
                            }
                        })}
                    </div>
                },
            )
        };

        let states = self.global.peers().borrow();

        let rows = peers.into_iter().map(|(id, peer)| {
            // The question this row's trash press puts up: neither the address nor
            // the credential is anywhere on this desk once the row is gone.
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

            // Where it stands, which is the server's answer. One not yet reported on
            // reads as `Connecting`.
            let link_state = states.iter().find(|link| link.id == id);
            let state = link_state.map(|link| link.state).unwrap_or_default();

            // Whether it is carrying over datagrams, which is not where it stands: a
            // link that gave up on that still carries over the control socket.
            let fast = link_state.is_some_and(|link| link.fast);

            // What it has failed to carry, which is otherwise invisible: a link
            // losing signal goes on working.
            let faults = link_state.map(|link| link.faults).unwrap_or_default();

            let address = peer.address.to_string();

            // The address tells one row from another until somebody names it, so an
            // unnamed peer is headed by it rather than drawn with it twice.
            let (name, reading) = match &peer.name {
                Some(name) => (name.clone(), Some(address)),
                None => (address, None),
            };

            html! {
                <div class="entity-row" data-test="peer" key={id.to_string()}>
                    <span class="entity-name">{name}</span>

                    <span class="entity-cell form-reading-row">
                        // One word for where the link stands. The state rides the
                        // attribute rather than the class alone, so a browser test
                        // asks the question a person asks.
                        <span
                            class={classes!("peer-state", state.short())}
                            data-test="peer-state"
                            data-state={state.short()}
                        >
                            {self.l10n.text(peer_state_key(state))}
                        </span>

                        // Only when it is on: a badge on every link would say nothing.
                        if fast {
                            <span
                                class="peer-state"
                                data-test="peer-fast"
                                title={self.l10n.text("peers-fast-hint")}
                            >
                                {self.l10n.text("peers-fast")}
                            </span>
                        }

                        // Only where there is something to say: a zero on every link
                        // is a number nobody reads.
                        if faults.any() {
                            <span
                                class={classes!("peer-state", "faulted")}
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
                            <span class="form-reading" data-test="peer-address">{address}</span>
                        }
                    </span>

                    <span class="entity-actions">
                        <button
                            ref={armed.then(|| self.peer_anchor.clone()).unwrap_or_default()}
                            type="button"
                            class="entity-action"
                            data-test="peer-remove"
                            title={self.l10n.text("peers-remove")}
                            onclick={link.callback(move |_: MouseEvent| {
                                Msg::ArmRemovePeer(Some(id))
                            })}
                        >
                            <span class="icon trash" />
                        </button>
                    </span>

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

        html! {
            <div class="form">
                <Note
                    text={self.l10n.text("peers-hint")}
                    detail={self.l10n.text("peers-hint-detail")}
                />

                // Said on the page and not only in the manual: a credential trusted
                // for more than it is worth is worse than none.
                <div class="banner banner-warning form-wide" data-test="peers-trust">
                    {self.l10n.text("peers-trust")}
                    <Help text={self.l10n.text("peers-trust-detail")} />
                </div>

                {own_key}
                {datagrams}
                {datagram_host}
                {datagram_port}

                if unbound {
                    // Under the two settings it is about rather than at the top of
                    // the page, where it would point backwards.
                    <div class="banner banner-warning form-wide" data-test="peers-udp-unbound">
                        {self.l10n.text("peers-udp-unbound")}
                        <Help text={self.l10n.text("peers-udp-unbound-detail")} />
                    </div>
                }

                {jitter}

                <div class="form-heading">{self.l10n.text("peers-joined")}</div>

                // The list and the place the next one goes, in one grid: the fields
                // are the row, drawn where it will be, and the ghost opens them.
                <div
                    class="entity-table form-wide"
                    data-test="peers-table"
                    // What it is called, where it stands, and the one press.
                    style="--entity-columns: auto minmax(0, 1fr) auto;"
                >
                    if peers_empty {
                        <span class="entity-empty">{self.l10n.text("peers-none")}</span>
                    }

                    {for rows}

                    if self.peer_adding {
                        // Three fields and the press, in the shape of the row it
                        // stands in.
                        <div class="entity-row" data-test="peer-draft">
                            <span class="entity-name">
                                <input
                                    class="entity-input"
                                    type="text"
                                    data-test="peer-add-address"
                                    placeholder={self.l10n.text("peers-add-address")}
                                    title={self.l10n.text("peers-add-address-hint")}
                                    value={draft.address.clone()}
                                    onchange={onaddress}
                                />
                            </span>

                            <span class="entity-cell form-reading-row">
                                <input
                                    class="entity-input"
                                    type="text"
                                    data-test="peer-add-name"
                                    placeholder={self.l10n.text("peers-add-name")}
                                    title={self.l10n.text("peers-add-name-hint")}
                                    value={draft.name.clone()}
                                    onchange={onname}
                                />

                                <input
                                    class="entity-input"
                                    type="text"
                                    data-test="peer-add-key"
                                    placeholder={self.l10n.text("peers-add-key")}
                                    title={self.l10n.text("peers-add-key-hint")}
                                    value={draft.key.clone()}
                                    onchange={onkey}
                                />
                            </span>

                            <span class="entity-actions">
                                // Shown while it cannot be pressed rather than
                                // withheld, or it is a button somebody spends the
                                // half-typed row looking for.
                                <button
                                    type="button"
                                    class="entity-action entity-action-primary"
                                    data-test="peer-add"
                                    disabled={!ready}
                                    title={self.l10n.text("peers-add")}
                                    onclick={link.callback(|_: MouseEvent| Msg::AddPeer)}
                                >
                                    <span class="icon check" />
                                </button>

                                <button
                                    type="button"
                                    class="entity-action"
                                    data-test="peer-add-cancel"
                                    title={self.l10n.text("peers-add-cancel")}
                                    onclick={link.callback(|_: MouseEvent| {
                                        Msg::AddingPeer(false)
                                    })}
                                >
                                    <span class="icon x-mark" />
                                </button>
                            </span>
                        </div>
                    } else {
                        <button
                            type="button"
                            class="entity-ghost"
                            data-test="peer-add-open"
                            title={self.l10n.text("peers-add")}
                            onclick={link.callback(|_: MouseEvent| Msg::AddingPeer(true))}
                        >
                            <span class="icon plus" />
                        </button>
                    }
                </div>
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

    fn server_page(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();
        let link = ctx.link();

        let server = self.global.server().borrow();

        let stored = props.server.bind.clone();
        let bind = stored.clone().unwrap_or_else(api::Bind::local);

        // The list belongs to the menu, which is the one the UDP setting opens. What
        // is left here is the line saying where livemix listens, and the press.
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

        // What the button says is the address itself rather than the name of the
        // choice that picked it. A row is read as a name against a number in the
        // menu, but the setting standing alone on the page is the number: it is
        // what somebody checks against a bookmark, and "All interfaces" is not
        // something that can be checked against anything.
        let host_button = html! {
            <>
                <button
                    ref={self.host_anchor.clone()}
                    type="button"
                    class="btn"
                    data-test="server-host"
                    onclick={link.callback(|_: MouseEvent| Msg::HostMenu(true))}
                >
                    <span class="icon globe-alt" aria-hidden="true" />
                    <span class="form-reading">{bind.host.clone()}</span>
                </button>
                {host_menu}
            </>
        };

        let auto = bind.is_random();

        // What the Fixed row's field holds: whatever is set, or the port livemix
        // used to have, which is the number an old bookmark holds.
        let fixed = if auto { SUGGESTED_PORT } else { bind.port };

        let onport = link.callback(move |e: Event| {
            let input: HtmlInputElement = e.target_unchecked_into();
            // Something that is not a number leaves the port where it was; refusing
            // it outright would need somewhere to say so.
            let port = input.value().trim().parse::<u16>().unwrap_or(fixed);
            Msg::SetPort(Some(port))
        });

        let port_field = html! {
            <input
                class="input-text input-short"
                type="number"
                min="1"
                max="65535"
                data-test="server-port-value"
                value={fixed.to_string()}
                onchange={onport}
            />
        };

        // livemix has no authentication of any kind, so this is not a footnote:
        // anything that can reach the address can mix, mute and reconfigure the
        // audio on this machine.
        let warning = (!bind.is_local()).then(|| {
            html! {
                <div class="banner banner-warning form-wide" data-test="server-remote-warning">
                    {self.l10n.text("server-remote-warning")}
                    <Help text={self.l10n.text("server-remote-warning-detail")} />
                </div>
            }
        });

        // Nothing stored is not `localhost:0` stored, though the controls show the
        // same for both: one follows the default, the other is a decision.
        let unset = stored.is_none().then(|| {
            html! {
                <Note
                    class="form-wide"
                    test="server-unset"
                    text={self.l10n.text("server-unset")}
                    detail={self.l10n.text("server-unset-detail")}
                />
            }
        });

        // Both halves of the row, and either can be waiting. The address is compared
        // against what is in force rather than what this process was launched with,
        // which would report every address as waiting once one had been changed.
        // What it still catches is an address that could not be bound, where stored
        // and in-force disagree.
        let pending = stored != server.binding || ctx.props().server.satellite != server.satellite;

        let satellite = {
            let on = ctx.props().server.satellite;

            self.field(
                "server-satellite",
                "server-satellite-hint",
                html! {
                    <button
                        type="button"
                        class="btn"
                        data-test="server-satellite"
                        aria-pressed={on.to_string()}
                        onclick={link.callback(move |_: MouseEvent| Msg::SetSatellite(!on))}
                    >
                        {self.l10n.text("server-satellite")}
                    </button>
                },
            )
        };

        let action = match &self.restarting {
            Some(Restarting::Following(origin)) => Some(html! {
                <span class="form-value" data-test="server-restarting">
                    {self.l10n.msg("server-restarting", &args([("url", origin.clone())]))}
                </span>
            }),
            // Nothing to watch for, said plainly rather than by leaving a page that
            // never moves.
            Some(Restarting::Lost) => Some(html! {
                <span class="form-value" data-test="server-restarting">
                    {self.l10n.text("server-restarting-lost")}
                </span>
            }),
            None if pending => Some(html! {
                <>
                    <button
                        type="button"
                        class="btn btn-primary"
                        data-test="server-apply"
                        onclick={link.callback(|_: MouseEvent| Msg::ApplyRestart)}
                    >
                        <span class="icon arrow-path" aria-hidden="true" />
                        <span>{self.l10n.text("server-apply")}</span>
                    </button>
                    <span class="form-hint">{self.follow_hint(ctx, &stored)}</span>
                </>
            }),
            None => None,
        };

        let pending_field =
            action.map(|action| self.field("server-pending", "server-pending-hint", action));

        // The path and a button, rather than either alone: the button opens the
        // folder on the machine livemix runs on, which is the wrong machine when
        // this page is open over the network.
        let logs = server.logs.clone().map(|path| {
            self.field(
                "server-logs",
                "server-logs-hint",
                html! {
                    <div class="form-reading-row">
                        // The same monospace the tracks directory is shown in: a path
                        // the server resolved, which may be typed elsewhere.
                        <span class="form-reading" data-test="server-logs">{path}</span>
                        <button
                            type="button"
                            class="btn"
                            data-test="server-logs-open"
                            onclick={link.callback(|_: MouseEvent| Msg::OpenLogs)}
                        >
                            <span class="icon folder-open" aria-hidden="true" />
                            <span>{self.l10n.text("server-logs-open")}</span>
                        </button>
                    </div>
                },
            )
        });

        html! {
            <div class="form">
                <Note
                    text={self.l10n.text("server-hint")}
                    detail={self.l10n.text("server-hint-detail")}
                />

                {self.setting(
                    "server-address",
                    "server-address-hint",
                    host_button,
                    Some(link.callback(|()| Msg::ClearBind)),
                )}

                {self.field("server-port", "server-port-hint", html! {
                    <div class="segmented-column segmented-table" data-test="server-port">
                        {self.choice(
                            self.l10n.text("server-port-auto"),
                            auto,
                            link.callback(|()| Msg::SetPort(None)),
                        )}
                        {self.choice_field(
                            self.l10n.text("server-port-fixed"),
                            !auto,
                            link.callback(move |()| Msg::SetPort(Some(fixed))),
                            port_field,
                        )}
                    </div>
                })}

                {warning}
                {unset}

                {self.reading("server-bound", server.bound.clone())}

                {logs}

                {satellite}
                {pending_field}
            </div>
        }
    }

    /// What pressing apply will do to this page, said before it is pressed.
    fn follow_hint(&self, ctx: &Context<Self>, stored: &Option<api::Bind>) -> AttrValue {
        let Some(bind) = stored else {
            return self.l10n.text("server-follow-command-line");
        };

        if bind.is_random() {
            return self.l10n.text("server-follow-random");
        }

        match self.restart_origin(ctx) {
            Some(origin) => {
                AttrValue::from(self.l10n.msg("server-follow", &args([("url", origin)])))
            }
            None => self.l10n.text("server-follow-random"),
        }
    }

    /// Where livemix is expected to come back, as a whole origin this page can
    /// be sent to, or `None` if that cannot be worked out from here.
    fn restart_origin(&self, ctx: &Context<Self>) -> Option<String> {
        let bind = ctx.props().server.bind.as_ref()?;

        // A port the machine picks is one nothing knows until it has been
        // picked, and the server that would have said is the one restarting.
        if bind.is_random() {
            return None;
        }

        // A wildcard is not somewhere a browser can be sent, nor a move: a server
        // listening on every interface still listens on the one this page arrived
        // over.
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
            .filter(|p| matches!(p.direction, Direction::Output) && p.monitor)
            .map(|p| {
                html! {
                    <span class="member-token port-token" style={p.style.port_style()}>
                        {p.name.clone()}
                    </span>
                }
            })
            .collect::<Vec<_>>();

        // The same question `SoloMode::Auto` asks, off the same list, so the
        // page cannot say one thing while the audio backend does another.
        let has_monitor = !monitors.is_empty();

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
                <span class="member-preview" data-test="solo-monitors">{for monitors}</span>
            }
        };

        let modes = SoloMode::ALL
            .into_iter()
            .map(|mode| Choice::new(mode, self.l10n.text(mode_label(mode))))
            .collect::<Vec<_>>();

        // `Auto` is the one mode whose meaning depends on the machine: flagging an
        // output as a monitor changes what solo does, so which of the two is in
        // force is said.
        let in_force = matches!(solo.mode, SoloMode::Auto).then(|| {
            let routing = solo.mode.resolve(has_monitor);

            html! {
                <span class="form-hint" data-test="solo-mode-in-force">
                    {self.l10n.msg("solo-mode-in-force", &args([
                        ("mode", self.l10n.text(routing_label(routing)).to_string()),
                    ]))}
                </span>
            }
        });

        // In place there is no cue to trim, so the control is absent rather than
        // dead.
        // What a double-click puts back. Read off the `Default` the payload is
        // decoded against, so a default that moves takes the reset with it.
        let fresh = SoloConfig::default();

        let level_field = (!solo.mode.resolve(has_monitor).is_in_place()).then(|| {
            self.setting(
                "solo-level",
                "solo-level-hint",
                db_range(
                    "solo-level",
                    SoloConfig::MIN_LEVEL_DB as i32,
                    SoloConfig::MAX_LEVEL_DB as i32,
                    solo.level_db.round() as i32,
                    false,
                    link.callback(Msg::SetSoloLevel),
                ),
                Some(link.callback(move |()| Msg::SetSoloLevel(fresh.level_db.round() as i32))),
            )
        });

        html! {
            <div class="form">
                <Note
                    text={self.l10n.text("solo-hint")}
                    detail={self.l10n.text("solo-hint-detail")}
                />

                // The same control every other closed choice is, with the reading
                // under it saying what `Auto` resolved to; see `Settings::chooser`.
                {self.setting("solo-mode", "solo-mode-hint", html! {
                    <>
                        <Select<SoloMode>
                            current={solo.mode}
                            options={modes}
                            prompt={self.l10n.text("solo-mode")}
                            help={self.l10n.text("solo-mode-hint")}
                            test="solo-mode"
                            onchange={link.callback(Msg::SetSoloMode)} />
                        {in_force}
                    </>
                }, Some(link.callback(move |()| Msg::SetSoloMode(fresh.mode))))}

                // The same button and menu the strip's own tap uses: the same four
                // points on the same strip.
                {self.setting("solo-tap", "solo-tap-hint", html! {
                    <TapSelect
                        current={solo.insertion}
                        prompt={self.l10n.text("solo-tap")}
                        test="solo-tap"
                        onchange={link.callback(Msg::SetSolo)} />
                }, Some(link.callback(move |()| Msg::SetSolo(fresh.insertion))))}

                {self.setting(
                    "solo-mute",
                    "solo-mute-hint",
                    self.switch(
                        "solo-mute",
                        solo.ignores_mute,
                        link.callback(Msg::SetSoloIgnoresMute),
                    ),
                    Some(link.callback(move |()| Msg::SetSoloIgnoresMute(fresh.ignores_mute))),
                )}

                {self.setting(
                    "solo-exclusive",
                    "solo-exclusive-hint",
                    self.switch(
                        "solo-exclusive",
                        solo.exclusive,
                        link.callback(Msg::SetSoloExclusive),
                    ),
                    Some(link.callback(move |()| Msg::SetSoloExclusive(fresh.exclusive))),
                )}

                {self.setting("solo-dim", "solo-dim-hint", db_range(
                    "solo-dim",
                    DIM_FLOOR_DB,
                    0,
                    dim_to_knob(solo.dim_db),
                    true,
                    link.callback(Msg::SetSoloDim),
                ), Some(link.callback(move |()| Msg::SetSoloDim(dim_to_knob(fresh.dim_db)))))}

                {level_field}

                {self.field("solo-monitors", "solo-monitors-hint", monitors)}
            </div>
        }
    }

    /// Ask the server what it has set aside.
    fn ask_retired(&self, ctx: &Context<Self>) {
        let on_takes = ctx.link().callback(|response: api::RetiredTakesResponse| {
            Msg::RetiredTakes(
                Rc::new(response.takes),
                Rc::from(response.directory.as_str()),
            )
        });

        self.global.retired_takes(on_takes);
    }

    /// **Every take the reaping pass set aside, and what took it.**
    ///
    /// The page exists to be read rather than to tidy: recordings were going
    /// missing and nothing anywhere said what had taken them, so what is worth
    /// having here is the reason and the hour beside each name. Removing them
    /// is offered because a directory that only grows is its own problem, not
    /// because clearing it is the point.
    fn retired_page(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        let takes = self.retired.clone().unwrap_or_default();
        let empty = takes.is_empty();

        // Nothing asked for yet reads as nothing to say, not as an empty
        // directory: the two are different answers and only one of them is
        // worth drawing a note for.
        let asked = self.retired.is_some();

        let rows = takes.iter().map(|take| {
            let file = take.file.clone();
            let armed = self.confirm_retired == Some(RetiredTarget::One(file.clone()));

            let confirm = armed.then(|| {
                let file = file.clone();

                html! {
                    <Confirm
                        prompt={self.l10n.msg(
                            "retired-remove-prompt",
                            &args([("name", file.as_str())]),
                        )}
                        cost={self.l10n.text("retired-remove-cost")}
                        action={self.l10n.text("retired-remove-action")}
                        anchor={self.retired_anchor.clone()}
                        onconfirm={link.callback(move |()| {
                            Msg::RemoveRetired(RetiredTarget::One(file.clone()))
                        })}
                        oncancel={link.callback(|()| Msg::ArmRemoveRetired(None))}
                        test="retired-remove-confirm"
                    />
                }
            });

            let arm = {
                let file = file.clone();

                link.callback(move |_: MouseEvent| {
                    Msg::ArmRemoveRetired(Some(RetiredTarget::One(file.clone())))
                })
            };

            html! {
                <div class="entity-row" data-test="retired-row">
                    <span class="entity-name" title={take.file.clone()}>
                        {take.file.clone()}
                    </span>

                    <span class="entity-cell" data-test="retired-reason">
                        {self.l10n.text(match take.reason {
                            api::RetiredReason::Unnamed => "retired-reason-unnamed",
                        })}
                    </span>

                    <span class="entity-cell" data-test="retired-pass">
                        {self.l10n.text(match take.pass {
                            api::RetiredPass::Startup => "retired-pass-startup",
                            api::RetiredPass::AfterRecording => "retired-pass-after-recording",
                        })}
                    </span>

                    <span class="entity-cell" data-test="retired-when">
                        {when(take.at, &self.l10n)}
                    </span>

                    <span class="entity-cell" data-test="retired-size">{size(take.bytes)}</span>

                    <span class="entity-actions">
                        <button
                            type="button"
                            class="entity-action"
                            data-test="retired-remove"
                            ref={self.retired_anchor.clone()}
                            title={self.l10n.text("retired-remove-action")}
                            onclick={arm}
                        >
                            <span class="icon trash" />
                        </button>
                    </span>

                    {confirm}
                </div>
            }
        });

        let all_armed = self.confirm_retired == Some(RetiredTarget::All);

        let confirm_all = all_armed.then(|| {
            html! {
                <Confirm
                    prompt={self.l10n.msg(
                        "retired-remove-all-prompt",
                        &args([("count", takes.len())]),
                    )}
                    cost={self.l10n.text("retired-remove-cost")}
                    action={self.l10n.text("retired-remove-all-action")}
                    anchor={self.retired_anchor.clone()}
                    onconfirm={link.callback(|()| Msg::RemoveRetired(RetiredTarget::All))}
                    oncancel={link.callback(|()| Msg::ArmRemoveRetired(None))}
                    test="retired-remove-all-confirm"
                />
            }
        });

        html! {
            <div class="form">
                <Note
                    text={self.l10n.text("retired-hint")}
                    detail={self.l10n.text("retired-hint-detail")}
                />

                if !self.retired_directory.is_empty() {
                    {self.reading("retired-directory", self.retired_directory.to_string())}
                }

                <div
                    class="entity-table form-wide"
                    data-test="retired-table"
                    // The name, then the three readings that say what happened
                    // to it, then the size, then the one press.
                    style="--entity-columns: minmax(0, 1fr) auto auto auto auto auto;"
                >
                    if empty && asked {
                        <span class="entity-empty">{self.l10n.text("retired-none")}</span>
                    }

                    {for rows}
                </div>

                if !empty {
                    <div class="form-actions">
                        <button
                            type="button"
                            class="btn danger"
                            data-test="retired-remove-all"
                            ref={self.retired_anchor.clone()}
                            onclick={link.callback(|_: MouseEvent| {
                                Msg::ArmRemoveRetired(Some(RetiredTarget::All))
                            })}
                        >
                            <span class="icon trash" />
                            <span>{self.l10n.text("retired-remove-all-action")}</span>
                        </button>

                        {confirm_all}
                    </div>
                }
            </div>
        }
    }

    fn tracks_page(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let stored = ctx.props().tracks.directory.clone();

        let value = stored
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();

        // On change rather than input, like the address field: storing every
        // keystroke would write a row every other browser is watching, per letter.
        let onchange = link.callback(Msg::SetTracksDirectory);
        let onreset = link.callback(|()| Msg::SetTracksDirectory(String::new()));

        let in_use = self.global.transport().borrow().directory.clone();

        html! {
            <div class="form">
                <Note
                    text={self.l10n.text("tracks-directory-hint")}
                    detail={self.l10n.text("tracks-directory-hint-detail")}
                />

                {self.setting(
                    "tracks-directory",
                    "tracks-directory-detail",
                    html! {
                        // Joined to the button that gives the path up, which is what
                        // says there is a default: the double-click that resets every
                        // other row selects a word in a text field.
                        <TextInput
                            test="tracks-directory"
                            placeholder={self.l10n.text("tracks-directory-default")}
                            reset_title={self.l10n.text("tracks-directory-reset")}
                            {value}
                            {onreset}
                            {onchange}
                        />
                    },
                    Some(link.callback(|()| Msg::SetTracksDirectory(String::new()))),
                )}

                // What is actually being written into. Empty on a machine with no
                // data directory, where recording is unavailable.
                {self.field("tracks-directory-in-use", "tracks-directory-in-use-hint", html! {
                    <span class="form-reading" data-test="tracks-directory-in-use">
                        {if in_use.is_empty() {
                            self.l10n.text("tracks-directory-none").to_string()
                        } else {
                            in_use
                        }}
                    </span>
                })}

                <div class="form-rule" />

                // A zoom has to hold something still, and which depends on what the
                // hand is doing; see `api::ZoomFocus`.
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

                // Rehearsing a passage against editing one; see
                // `api::TracksConfig::return_on_stop`.
                {self.setting(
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

    fn layout_page(&self, ctx: &Context<Self>) -> Html {
        let themes = Theme::ALL
            .into_iter()
            .map(|theme| Choice::new(theme, self.l10n.text(theme.label())).key(theme.key()))
            .collect::<Vec<_>>();

        html! {
            <div class="form">
                <Note
                    text={self.l10n.text("layout-hint")}
                    detail={self.l10n.text("layout-hint-detail")}
                />

                // Which desk this is read on, beside the arrangement: both are what
                // the workspace looks like and both are the session's.
                {self.chooser("theme", "theme-hint",
                    themes,
                    ctx.props().theme.theme,
                    ctx.link().callback(Msg::SetTheme),
                    ctx.link().callback(|()| Msg::SetTheme(Theme::default())))}

                {self.field("layout-reset", "layout-reset-hint", html! {
                    <button
                        type="button"
                        class="btn btn-danger"
                        data-test="layout-reset"
                        onclick={ctx.link().callback(|_: MouseEvent| Msg::ResetLayout)}
                    >
                        <span class="icon arrow-path" />
                        <span>{self.l10n.text("layout-reset-action")}</span>
                    </button>
                })}
            </div>
        }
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

    /// One reported value, named. A field of the page's own form rather than a
    /// row of a block set into it: what the graph reports and what livemix asks
    /// of it are the same shape, so they line up in the same two columns.
    fn reading(&self, label: &str, value: impl Into<AttrValue>) -> Html {
        self.named_reading(self.l10n.text(label), value)
    }

    /// [`Self::reading`] with the label already resolved, for a row whose name
    /// is not one fixed key — the clock page, which reads in the running
    /// backend's vocabulary. See [`Self::word`].
    fn named_reading(&self, label: AttrValue, value: impl Into<AttrValue>) -> Html {
        let value = value.into();

        html! {
            <div class="form-field">
                <span class="form-label">{label}</span>
                <span class="form-value">{value}</span>
            </div>
        }
    }

    /// A button per choice, with the current one marked. The same shape the
    /// insertion toggles on the per-strip dialog have, so every page in the
    /// application reads alike.
    fn choice(&self, label: impl Into<Html>, active: bool, on_pick: Callback<()>) -> Html {
        let label = label.into();
        let onclick = on_pick.reform(|_: MouseEvent| ());

        html! {
            <button
                type="button"
                class={classes!("form-toggle", active.then_some("active"))}
                aria-pressed={active.to_string()}
                {onclick}
            >
                {label}
            </button>
        }
    }

    /// A setting that is on or off, as the one button it is; see
    /// [`Switch`], which is the control and the reasoning it carries.
    fn switch(&self, test: &'static str, on: bool, onchange: Callback<bool>) -> Html {
        html! { <Switch {on} {onchange} test={test} /> }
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
        extra: Option<Callback<Callback<()>, Html>>,
    ) -> Html
    where
        T: Copy + PartialEq + 'static,
    {
        form::chooser_with(
            &self.l10n, key, hint, options, current, on_change, reset, extra,
        )
    }

    fn choice_field(
        &self,
        label: impl Into<Html>,
        active: bool,
        on_pick: Callback<()>,
        field: Html,
    ) -> Html {
        let label = label.into();
        let onclick = on_pick.reform(|_: MouseEvent| ());

        html! {
            <div class={classes!("form-toggle", active.then_some("active"))}>
                <button
                    type="button"
                    class="form-toggle-label"
                    aria-pressed={active.to_string()}
                    {onclick}
                >
                    {label}
                </button>
                {field}
            </div>
        }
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
            None => self.l10n.text("clock-wanted-hint-no-rate"),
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

        // Or a typed rate leaves the button naming nothing. `None` sorts first,
        // which is where Auto is already drawn.
        if let Some(rate) = current {
            include_current(&mut options, current, hz(rate), rate.to_string());
        }

        let extra = {
            let onchange = link.callback(|rate| Msg::SetRate(Some(rate)));

            Callback::from(move |close: Callback<()>| {
                let onchange = onchange.clone();

                let on_commit = Callback::from(move |rate: u32| {
                    close.emit(());
                    onchange.emit(rate);
                });

                html! {
                    <NumberField<u32>
                        value={current}
                        min={GraphConfig::MIN_RATE}
                        max={GraphConfig::MAX_RATE}
                        {on_commit}
                        title={AttrValue::from("Hz")}
                        test="clock-rate-custom"
                    />
                }
            })
        };

        self.chooser_with(
            "clock-wanted-rate",
            "clock-wanted-rate-hint",
            options,
            current,
            link.callback(Msg::SetRate),
            link.callback(|()| Msg::SetRate(GraphConfig::default().rate)),
            Some(extra),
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

        // A payload that will not serialize is a bug, and sending nothing beats
        // sending something unreadable to every client.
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

    /// Store where livemix should listen. Storing is emphatically not applying:
    /// see [`Settings::server_page`].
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

        let heading = html! {
            <>
                <div class="form-rule" />
                <span class="form-heading">
                    {self.l10n.text("clock-devices")}
                    <Help text={self.l10n.text("clock-devices-hint")} />
                </span>
            </>
        };

        if devices.is_empty() {
            return html! {
                <>
                    {heading}
                    <span class="form-hint">{self.l10n.text("clock-device-none")}</span>
                </>
            };
        }

        // The row that stands for none of them, and where the section starts: naming
        // one unasked would be the page picking an endpoint out of a hat.
        let mut options = vec![Choice::new(
            String::new(),
            self.l10n.text("clock-device-pick"),
        )];

        let stored = self.device_periods();

        for device in &devices {
            // What it is, because the name does not say: a sound card is published
            // twice under one friendly name on Windows.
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

            // What it has been asked for, on the row that names it, so the picker
            // says which devices have an answer without being opened.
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

        // This device's own rate, not the desk's: only a rate turns a period into a
        // time, and a microphone at 44.1k beside speakers at 48k is an ordinary
        // laptop.
        let rate = chosen.rate;

        // What this device says it will take, so its menu offers sizes it takes
        // rather than the powers of two everything else thinks in.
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
            // Not `Auto`, which on the desk's row means livemix picking; here it
            // means this device takes the desk's, a number one row up.
            None => self.l10n.text("clock-device-desk"),
        };

        // What this device is doing, and then what it will do, in the order the
        // desk's own rows are in: asked-for and running are two facts, and the
        // first must
        // never be read as the second.
        //
        // Every one of them is `clock-unknown` where the device did not say,
        // rather than the row being absent — a machine older than
        // `IAudioClient3` answers none of the period questions, and a section
        // whose rows come and go is one nobody can tell "not asked" from "not
        // answered" in.
        let readings = html! {
            <>
                {self.reading("clock-device-running", match chosen.running {
                    Some(period) => frames(&self.l10n, Some(period), rate),
                    // Nothing is patched through it. It is still a device with a
                    // size to set — the size is what it will be opened at — so
                    // the row says why it is blank rather than saying nothing.
                    None => self.l10n.text("clock-device-closed"),
                })}

                // The buffer audio actually moves through, which is not the period
                // above: the period is how often the device wakes livemix, and this
                // is what that wake is served out of. A shared-mode engine holds
                // several periods' worth.
                {self.reading("clock-device-buffer", match chosen.buffer {
                    Some(buffer) => frames(&self.l10n, Some(buffer), rate),
                    None => self.l10n.text("clock-device-closed"),
                })}

                {self.reading("clock-device-rate", hz(&self.l10n, rate))}
                {self.reading("clock-device-channels", match chosen.channels {
                    Some(channels) => AttrValue::from(self.l10n.msg(
                        "clock-device-channels-value",
                        &args([("channels", channels.to_string())]),
                    )),
                    None => self.l10n.text("clock-unknown"),
                })}
                {self.reading("clock-device-default",
                    frames(&self.l10n, reports.map(|p| p.default), rate))}

                // The range this device reports, and the unit that makes it a list:
                // "128 to 480" on a device counting in 128s is three sizes.
                {self.reading("clock-device-range", match reports {
                    Some(periods) => AttrValue::from(self.l10n.msg(
                        "clock-limits-value-step",
                        &args([
                            ("min", periods.min.to_string()),
                            ("max", periods.max.to_string()),
                            ("step", periods.fundamental.to_string()),
                        ]),
                    )),
                    None => self.l10n.text("clock-unknown"),
                })}
            </>
        };

        html! {
            <>
                {picker}
                {readings}

                <div
                    class="form-field"
                    title={self.l10n.text("settings-reset-hint")}
                    ondblclick={link.callback(|event: MouseEvent| {
                        event.prevent_default();
                        Msg::SetDevicePeriod(None)
                    })}
                >
                    <label class="form-label">
                        {self.l10n.text("clock-device-size")}
                        <Help text={AttrValue::from(self.l10n.msg(
                            "clock-device-size-hint",
                            &args([("device", label.clone())]),
                        ))} />
                    </label>
                    <button
                        ref={self.device_sizes_anchor.clone()}
                        type="button"
                        class="btn value-select fill"
                        aria-haspopup="menu"
                        aria-expanded={open.to_string()}
                        data-test="clock-device-size"
                        onclick={link.callback(move |_: MouseEvent| Msg::ToggleDeviceSizes(!open))}
                    >
                        <span class="fill">{size_label}</span>
                        <span class="icon chevron-down" />
                    </button>
                    {menu}
                </div>

                // Beside the size they are about, which is this device's. Out of
                // range first: a size the device will not run is a bigger fact than
                // one it rounded.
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

        // The unit is only named by `clock-rounded`, which is the branch that has
        // one to name.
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

/// The bottom of the dim slider, and the point at which it means silence rather
/// than a level.
const DIM_FLOOR_DB: i32 = -60;

/// The stored dim as a position on the slider.
fn dim_to_knob(db: f32) -> i32 {
    if db <= DIM_FLOOR_DB as f32 {
        return DIM_FLOOR_DB;
    }

    (db.round() as i32).clamp(DIM_FLOOR_DB, SoloConfig::MAX_DIM_DB as i32)
}

/// A position on the slider as the dim to store. The bottom of the travel is
/// silence, which is [`SoloConfig::MIN_DIM_DB`] rather than the -60 dB it is
/// drawn at; see [`DIM_FLOOR_DB`].
fn dim_from_knob(knob: i32) -> f32 {
    if knob <= DIM_FLOOR_DB {
        return SoloConfig::MIN_DIM_DB;
    }

    (knob as f32).clamp(SoloConfig::MIN_DIM_DB, SoloConfig::MAX_DIM_DB)
}

/// A slider in whole decibels, reading out what it is set to.
fn db_range(
    test: &'static str,
    min: i32,
    max: i32,
    value: i32,
    floor_is_silence: bool,
    on_change: Callback<i32>,
) -> Html {
    let oninput = on_change.reform(move |e: InputEvent| {
        let input: HtmlInputElement = e.target_unchecked_into();
        str::parse::<i32>(&input.value()).unwrap_or(0)
    });

    let label = if floor_is_silence && value <= min {
        "-∞ dB".to_owned()
    } else {
        format!("{value} dB")
    };

    html! {
        <div class="form-range">
            <input
                class="form-range-input"
                type="range"
                data-test={test}
                min={min.to_string()}
                max={max.to_string()}
                value={value.to_string()}
                {oninput} />
            <span class="form-range-value">{label}</span>
        </div>
    }
}

/// What a mode is called on the page.
fn mode_label(mode: SoloMode) -> &'static str {
    match mode {
        SoloMode::Auto => "solo-mode-auto",
        SoloMode::Cue => "solo-mode-cue",
        SoloMode::InPlace => "solo-mode-in-place",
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

/// What a resolved mode is called, for saying which one `Auto` settled on.
fn routing_label(routing: SoloRouting) -> &'static str {
    match routing {
        SoloRouting::Cue => "solo-mode-cue",
        SoloRouting::InPlace => "solo-mode-in-place",
    }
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

    // Reachable and not reached: Windows lets the shared engine's period move only
    // while nothing else is using the device.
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

#[cfg(test)]
mod tests {
    use super::{Settings, SettingsTab, device_running_hint, devices_of, remedies};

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

        // The rate too, which is the desk's on neither: livemix asks the engine to
        // convert.
        assert_eq!(mic_row.rate, Some(44_100));
        assert_eq!(interface_row.rate, Some(48_000));

        // And what is open is not what is merely reported: the interface has a
        // stream on it and the microphone has not.
        assert_eq!(interface_row.running, Some(144));
        assert_eq!(mic_row.running, None);

        // The buffer that period is served out of, which is its own number: a device
        // woken every 144 frames holds three of them.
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

        // Read in the order a person reads them, not by an identifier that on
        // Windows is a GUID.
        assert_eq!(
            listed.iter().map(|d| d.label.as_str()).collect::<Vec<_>>(),
            ["Line In", "Speakers"]
        );

        // And a backend that is not running has no devices to offer.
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

        // Nothing to write is not a refusal: the button has no work until the wanted
        // size moves off the one in force.
        assert_eq!(remedies(graph, true, true), (true, false));

        // The daemon's settings object is not bound. Worth waiting on, so the switch
        // stays.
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

        // And the buffer section's own names are not among them: it is headed inside
        // the page.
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

        // Reachable and reached, which is the ordinary case and says nothing.
        assert_eq!(device_running_hint(288, 288, Some(periods)), None);

        // Reachable and not reached: something else has the engine, which is what is
        // said rather than a rounding.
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

        // The unit is the whole of the explanation, so a device that never said what
        // it counts in cannot be given it.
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

/// **When a take was set aside, in the reader's own zone**, as a date and a
/// time: what is being worked out here is which run of livemix took it, and a
/// clock with no day on it cannot answer that.
///
/// Zero is a clock the server could not read rather than 1970, and says so.
fn when(at: u64, l10n: &L10n) -> String {
    if at == 0 {
        return l10n.text("retired-when-unknown").to_string();
    }

    // Unix *seconds* over the wire, milliseconds in a `Date`.
    let date = js_sys::Date::new(&JsValue::from_f64(at as f64 * 1000.0));

    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        date.get_full_year(),
        date.get_month() + 1,
        date.get_date(),
        date.get_hours(),
        date.get_minutes(),
    )
}

/// How much disk a set-aside take is holding, which is what somebody deciding
/// whether to keep it is weighing.
fn size(bytes: u64) -> String {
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
