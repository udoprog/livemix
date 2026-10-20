//! The stored form of the window layout: what is written to the database and
//! read back, one version bump apart from the runtime `Window`/`WinUi` shapes
//! it converts to and from.

use std::collections::{BTreeSet, HashMap};

use api::{ChainHost, Direction, GlobalId, GraphLinkId, PluginId, SampleTarget, ValueExt};
use musli::{Decode, Encode};

use crate::components::{
    Attack, ConfigTarget, DspView, FIRST_VIEW, Release, RtaView, Section, SettingsTab,
};
use crate::stored::is_default;

use super::geometry::{
    DEFAULT_DOCK_PERCENT, DockSide, MIN_STACK_PERCENT, finite_or, viewport_size,
};
use super::{
    Opened, RoutingEnd, RoutingFilter, RoutingKinds, RulesFilter, WinUi, Window, WindowKind,
};

/// What the workspace itself is stored under. Each window is a key of its own
/// beside this one; see [`api::window_key`].
pub(super) const LAYOUT_KEY: api::ConfigKey = api::ConfigField::Layout.key();

/// Where the windows are is the clearest thing a session owns: joining one is
/// meant to put the surface back the way that session left it.
pub(super) const LAYOUT_SCOPE: api::ConfigScope = api::ConfigScope::Session;

/// Bumped when a stored layout would be read wrongly rather than merely
/// incompletely.
pub(super) const LAYOUT_VERSION: u32 = 6;

/// Bumped when one window's stored row would be read wrongly. It is versioned
/// separately from the workspace holding it, because the two are separate rows
/// now and a change to one is not a change to the other.
pub(super) const WINDOW_VERSION: u32 = 2;

/// That this session has been arranged at all.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(super) struct StoredLayout {
    version: u32,
}

/// The edit window's aim, as stored.
#[derive(Debug, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
enum StoredConfigTarget {
    Port { port: String },
    Bus { bus: String },
    BusInput { bus: String, port: String },
    Dca { dca: String },
    Controller { controller: String },
    Node { node: String },
    Track { track: String },
}

impl StoredConfigTarget {
    fn from_target(target: ConfigTarget) -> Self {
        match target {
            ConfigTarget::Port(port) => Self::Port {
                port: port.to_string(),
            },
            ConfigTarget::Bus(bus) => Self::Bus {
                bus: bus.to_string(),
            },
            ConfigTarget::BusInput(bus, port) => Self::BusInput {
                bus: bus.to_string(),
                port: port.to_string(),
            },
            ConfigTarget::Dca(dca) => Self::Dca {
                dca: dca.to_string(),
            },
            ConfigTarget::Controller(controller) => Self::Controller {
                controller: controller.to_string(),
            },
            ConfigTarget::Node(node) => Self::Node {
                node: node.to_string(),
            },
            ConfigTarget::Track(track) => Self::Track {
                track: track.to_string(),
            },
        }
    }

    /// An identifier that no longer parses is dropped rather than failing the
    /// load; see [`StoredFilter::into_filter`]. The window then opens aimed at
    /// nothing, which it already has to be able to do.
    fn into_target(self) -> Option<ConfigTarget> {
        Some(match self {
            Self::Port { port } => ConfigTarget::Port(port.parse().ok()?),
            Self::Bus { bus } => ConfigTarget::Bus(bus.parse().ok()?),
            Self::BusInput { bus, port } => {
                ConfigTarget::BusInput(bus.parse().ok()?, port.parse().ok()?)
            }
            Self::Dca { dca } => ConfigTarget::Dca(dca.parse().ok()?),
            Self::Controller { controller } => ConfigTarget::Controller(controller.parse().ok()?),
            Self::Node { node } => ConfigTarget::Node(node.parse().ok()?),
            Self::Track { track } => ConfigTarget::Track(track.parse().ok()?),
        })
    }
}

/// The keying window's aim, as stored: one detector, named by the strip it runs
/// on and its own identifier.
#[derive(Debug, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
enum StoredEffect {
    Port { port: String, plugin: String },
    Bus { bus: String, plugin: String },
}

impl StoredEffect {
    fn from_target((host, plugin): (ChainHost, PluginId)) -> Self {
        let plugin = plugin.to_string();

        match host {
            ChainHost::Port { id } => Self::Port {
                port: id.to_string(),
                plugin,
            },
            ChainHost::Bus { id } => Self::Bus {
                bus: id.to_string(),
                plugin,
            },
        }
    }

    /// An identifier that no longer parses is dropped, exactly as
    /// [`StoredConfigTarget::into_target`] drops one: the window then shows the
    /// grid with nothing selected beneath it, which is how it opens anyway.
    fn into_target(self) -> Option<(ChainHost, PluginId)> {
        Some(match self {
            Self::Port { port, plugin } => (
                ChainHost::Port {
                    id: port.parse().ok()?,
                },
                plugin.parse().ok()?,
            ),
            Self::Bus { bus, plugin } => (
                ChainHost::Bus {
                    id: bus.parse().ok()?,
                },
                plugin.parse().ok()?,
            ),
        })
    }
}

/// A chain-narrowed routing window's aim, as stored: the strip the chain runs
/// on.
#[derive(Debug, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
enum StoredChain {
    Port { port: String },
    Bus { bus: String },
}

impl StoredChain {
    fn from_host(host: ChainHost) -> Self {
        match host {
            ChainHost::Port { id } => Self::Port {
                port: id.to_string(),
            },
            ChainHost::Bus { id } => Self::Bus {
                bus: id.to_string(),
            },
        }
    }

    /// Dropped where the identifier no longer parses, as [`StoredEffect`] is.
    fn into_host(self) -> Option<ChainHost> {
        Some(match self {
            Self::Port { port } => ChainHost::Port {
                id: port.parse().ok()?,
            },
            Self::Bus { bus } => ChainHost::Bus {
                id: bus.parse().ok()?,
            },
        })
    }
}

#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
enum StoredWindowKind {
    Mix,
    MixSettings,
    Surface,
    SurfaceSettings,
    Tracks,
    Rta,
    PortPlugins,
    BusPlugins,
    PortPlugin,
    BusPlugin,
    Routing,
    GraphInputs,
    GraphOutputs,
    Settings,
    Config,
    Dsp,
    Session,
    Rules,
    Inspector,
    Controls,
    Midi,
    MidiMapping,
    Raw,
    Logs,
    MidiMonitor,
    Controllers,
    Keyboard,
    Player,
    Library,
}

/// A routing window's filter, as stored.
#[derive(Debug, Default, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct StoredFilter {
    #[musli(default, skip_encoding_if = is_default)]
    from: Option<String>,
    #[musli(default, skip_encoding_if = is_default)]
    to: Option<String>,
    #[musli(default, skip_encoding_if = is_default)]
    bus: Option<String>,
    #[musli(default, skip_encoding_if = is_default)]
    effect: Option<StoredEffect>,
    #[musli(default, skip_encoding_if = is_default)]
    chain: Option<StoredChain>,
    #[musli(default)]
    device: Option<String>,
}

impl StoredFilter {
    fn from_filter(filter: RoutingFilter) -> Self {
        let token = |end: RoutingEnd| (!end.is_all()).then(|| end.to_string());

        Self {
            from: token(filter.from),
            to: token(filter.to),
            bus: None,
            effect: filter.effect.map(StoredEffect::from_target),
            chain: filter.chain.map(StoredChain::from_host),
            device: None,
        }
    }

    /// An identifier that no longer parses is dropped rather than failing the
    /// load: the rest of the arrangement is worth more than one window whose
    /// filter cannot be read.
    fn into_filter(self) -> RoutingFilter {
        let Self {
            from,
            to,
            bus,
            effect,
            chain,
            device,
        } = self;

        let both = bus
            .and_then(|id| id.parse().ok())
            .map(RoutingEnd::Bus)
            .or_else(|| {
                device
                    .and_then(|id| id.parse().ok())
                    .map(RoutingEnd::Device)
            });

        let end = |stored: Option<String>| match stored {
            Some(token) => RoutingEnd::parse(&token),
            None => both.unwrap_or_default(),
        };

        RoutingFilter {
            from: end(from),
            to: end(to),
            effect: effect.and_then(StoredEffect::into_target),
            chain: chain.and_then(StoredChain::into_host),
            seed: None,
        }
    }
}

/// One window, as stored under its own `window[0x…]` key.
///
/// Every field but `version` and `kind` is left out when it holds its own
/// default, so a field's absence has to mean "nobody chose" rather than a
/// choice. `player_feed` only reads that way because [`api::Insertion`]'s
/// default is its never-written sentinel: rows written while the default was
/// Post-FX left the field out too, and now come back unset.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(super) struct StoredWindow {
    version: u32,
    kind: StoredWindowKind,
    #[musli(default, skip_encoding_if = is_default)]
    view: Option<String>,
    #[musli(default, skip_encoding_if = is_default)]
    plugin: Option<String>,
    #[musli(default, skip_encoding_if = is_default)]
    filter: Option<StoredFilter>,
    #[musli(default, skip_encoding_if = is_default)]
    port: Option<String>,
    #[musli(default, skip_encoding_if = is_default)]
    link: Option<String>,
    #[musli(default, skip_encoding_if = is_default)]
    node: Option<String>,
    #[musli(default, skip_encoding_if = is_default)]
    end: Option<String>,
    #[musli(default, skip_encoding_if = is_default)]
    channel: Option<u32>,
    #[musli(default, skip_encoding_if = is_default)]
    raw: Option<api::RawTarget>,
    #[musli(default, skip_encoding_if = is_default)]
    open: bool,
    #[musli(default, skip_encoding_if = is_default)]
    floating: bool,
    #[musli(default, skip_encoding_if = is_default)]
    dock: DockSide,
    #[musli(default, skip_encoding_if = is_default)]
    region: Option<String>,
    #[musli(default, skip_encoding_if = is_default)]
    maximized: bool,
    #[musli(default, skip_encoding_if = is_default)]
    x: f64,
    #[musli(default, skip_encoding_if = is_default)]
    y: f64,
    width: f64,
    height: f64,
    #[musli(default, skip_encoding_if = is_default)]
    sized: bool,
    #[musli(default, skip_encoding_if = is_default)]
    share: Option<f64>,
    #[musli(default, skip_encoding_if = is_default)]
    dock_order: u32,
    #[musli(default, skip_encoding_if = is_default)]
    z: u32,
    #[musli(default, skip_encoding_if = is_default)]
    arranged: bool,
    #[musli(default, skip_encoding_if = is_default)]
    section: Option<StoredSection>,
    #[musli(default, skip_encoding_if = is_default)]
    toggled: Vec<u32>,
    #[musli(default, skip_encoding_if = is_default)]
    settings_tab: SettingsTab,
    #[musli(default, skip_encoding_if = is_default)]
    config_target: Option<StoredConfigTarget>,
    #[musli(default, skip_encoding_if = is_default)]
    session_target: Option<String>,
    #[musli(default, skip_encoding_if = is_default)]
    playlist: Vec<String>,
    /// Written only when switched off, since on is the default; a row that
    /// leaves it out reads as on, and so does an older row that stored `true`.
    #[musli(default, skip_encoding_if = is_default)]
    play_through: Option<bool>,
    #[musli(default, skip_encoding_if = is_default)]
    playlist_hidden: bool,
    #[musli(default, skip_encoding_if = is_default)]
    player_item: Option<String>,
    #[musli(default, skip_encoding_if = is_default)]
    player_target: Option<api::TrackTarget>,
    #[musli(default, skip_encoding_if = is_default)]
    player_feed: api::Insertion,
    #[musli(default, skip_encoding_if = is_default)]
    routing_kinds: RoutingKinds,
    #[musli(default, skip_encoding_if = is_default)]
    routing_open: BTreeSet<Opened>,
    #[musli(default, skip_encoding_if = is_default)]
    dsp_view: DspView,
    #[musli(default, skip_encoding_if = is_default)]
    rta_attack: Attack,
    #[musli(default, skip_encoding_if = is_default)]
    rta_release: Release,
    #[musli(default, skip_encoding_if = is_default)]
    rta_hidden: BTreeSet<SampleTarget>,
    #[musli(default, skip_encoding_if = is_default)]
    rta_view: RtaView,
    #[musli(default, skip_encoding_if = is_default)]
    rta_split: Option<f64>,
}

/// An equalizer's section, as stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
enum StoredSection {
    HighPass,
    LowPass,
    Band { index: usize },
}

impl StoredSection {
    fn from_section(section: Section) -> Self {
        match section {
            Section::HighPass => Self::HighPass,
            Section::LowPass => Self::LowPass,
            Section::Band(index) => Self::Band { index },
        }
    }

    /// A band the equalizer no longer has is not refused here: the panel clamps
    /// what it is given against the effect it is actually showing, exactly as it
    /// does for a section chosen and then deleted while the window is up.
    fn into_section(self) -> Section {
        match self {
            Self::HighPass => Section::HighPass,
            Self::LowPass => Section::LowPass,
            Self::Band { index } => Section::Band(index),
        }
    }
}

impl StoredWindow {
    pub(super) fn from_window(window: &Window) -> Self {
        let Window { kind, ui, open } = window;
        let (ui, open) = (ui.clone(), *open);

        let mut filter = None;
        let mut port = None;
        let mut link = None;
        let mut node = None;
        let mut end = None;
        let mut channel = None;
        let mut plugin = None;
        let mut raw = None;

        let (kind, view) = match *kind {
            WindowKind::Mix(view) => (StoredWindowKind::Mix, Some(view.to_string())),
            WindowKind::MixSettings(view) => {
                (StoredWindowKind::MixSettings, Some(view.to_string()))
            }
            WindowKind::Surface(id) => (StoredWindowKind::Surface, Some(id.to_string())),
            WindowKind::SurfaceSettings(id) => {
                (StoredWindowKind::SurfaceSettings, Some(id.to_string()))
            }
            WindowKind::Rta => (StoredWindowKind::Rta, None),
            WindowKind::Tracks => (StoredWindowKind::Tracks, None),
            WindowKind::Settings => (StoredWindowKind::Settings, None),
            WindowKind::Config => (StoredWindowKind::Config, None),
            WindowKind::Dsp => (StoredWindowKind::Dsp, None),
            WindowKind::Session => (StoredWindowKind::Session, None),
            WindowKind::Inspector => (StoredWindowKind::Inspector, None),
            WindowKind::Controls => (StoredWindowKind::Controls, None),
            WindowKind::Logs => (StoredWindowKind::Logs, None),
            WindowKind::Keyboard => (StoredWindowKind::Keyboard, None),
            WindowKind::Player => (StoredWindowKind::Player, None),
            WindowKind::Library => (StoredWindowKind::Library, None),
            WindowKind::Midi(only) => (
                StoredWindowKind::Midi,
                only.map(|controller| controller.to_string()),
            ),
            WindowKind::MidiMapping(id) => (StoredWindowKind::MidiMapping, Some(id.to_string())),
            WindowKind::MidiMonitor(only) => (
                StoredWindowKind::MidiMonitor,
                only.map(|subject| subject.to_string()),
            ),
            WindowKind::Controllers(only) => (
                StoredWindowKind::Controllers,
                only.map(|controller| controller.to_string()),
            ),
            WindowKind::Raw(target) => {
                raw = Some(target);
                (StoredWindowKind::Raw, None)
            }
            WindowKind::Rules(rules) => {
                let kind = match rules {
                    RulesFilter::All => StoredWindowKind::Rules,
                    RulesFilter::Port(id) => {
                        port = Some(id.to_string());
                        StoredWindowKind::Rules
                    }
                    RulesFilter::Device(id) => {
                        node = Some(id.to_string());
                        StoredWindowKind::Rules
                    }
                    RulesFilter::Link(id) => {
                        link = Some(id.to_string());
                        StoredWindowKind::Rules
                    }
                    RulesFilter::Crossing {
                        port: id,
                        channel: at,
                        end: to,
                    } => {
                        port = Some(id.to_string());
                        end = Some(to.to_string());
                        channel = at;
                        StoredWindowKind::Rules
                    }
                };

                (kind, None)
            }
            WindowKind::Routing(routing) => {
                let stored = StoredFilter::from_filter(routing);
                filter = (!is_default(&stored)).then_some(stored);
                (StoredWindowKind::Routing, None)
            }
            WindowKind::Plugin(host, id) => {
                plugin = Some(id.to_string());

                match host {
                    ChainHost::Port { id } => (StoredWindowKind::PortPlugin, Some(id.to_string())),
                    ChainHost::Bus { id } => (StoredWindowKind::BusPlugin, Some(id.to_string())),
                }
            }
        };

        Self {
            version: WINDOW_VERSION,
            kind,
            view,
            plugin,
            filter,
            port,
            link,
            node,
            end,
            channel,
            raw,
            open,
            floating: ui.floating,
            dock: ui.dock,
            region: ui.region.map(|region| region.to_string()),
            maximized: ui.maximized,
            x: ui.x,
            y: ui.y,
            width: ui.width,
            height: ui.height,
            sized: ui.sized,
            share: ui.share,
            dock_order: ui.dock_order,
            z: ui.z,
            arranged: ui.arranged,
            section: ui.section.map(StoredSection::from_section),
            toggled: ui.toggled.iter().map(|id| id.get()).collect(),
            settings_tab: ui.settings_tab,
            config_target: ui.config_target.map(StoredConfigTarget::from_target),
            session_target: ui.session_target.map(|id| id.to_string()),
            playlist: ui.playlist.iter().map(|id| id.to_string()).collect(),
            play_through: (!ui.play_through).then_some(false),
            playlist_hidden: ui.playlist_hidden,
            player_item: ui.player_item.map(|item| item.to_string()),
            player_target: ui.player_target,
            player_feed: ui.player_feed,
            routing_kinds: ui.routing_kinds,
            routing_open: ui.routing_open,
            dsp_view: ui.dsp_view,
            rta_attack: ui.rta_attack,
            rta_release: ui.rta_release,
            rta_hidden: ui.rta_hidden,
            rta_view: ui.rta_view,
            rta_split: ui.rta_split,
        }
    }

    pub(super) fn into_window(self) -> Option<Window> {
        if self.version != WINDOW_VERSION {
            return None;
        }

        let open = self.open;
        let id = match self.kind {
            StoredWindowKind::Mix => WindowKind::Mix(
                self.view
                    .as_deref()
                    .and_then(|id| id.parse().ok())
                    .unwrap_or(FIRST_VIEW),
            ),
            StoredWindowKind::MixSettings => WindowKind::MixSettings(
                self.view
                    .as_deref()
                    .and_then(|id| id.parse().ok())
                    .unwrap_or(FIRST_VIEW),
            ),
            StoredWindowKind::Surface => {
                WindowKind::Surface(self.view.as_deref().and_then(|id| id.parse().ok())?)
            }
            StoredWindowKind::SurfaceSettings => {
                WindowKind::SurfaceSettings(self.view.as_deref().and_then(|id| id.parse().ok())?)
            }
            StoredWindowKind::Rta => WindowKind::Rta,
            StoredWindowKind::Tracks => WindowKind::Tracks,
            StoredWindowKind::Settings => WindowKind::Settings,
            StoredWindowKind::Config => WindowKind::Config,
            StoredWindowKind::Dsp => WindowKind::Dsp,
            StoredWindowKind::Session => WindowKind::Session,
            StoredWindowKind::Inspector => WindowKind::Inspector,
            StoredWindowKind::Controls => WindowKind::Controls,
            StoredWindowKind::Logs => WindowKind::Logs,
            StoredWindowKind::Keyboard => WindowKind::Keyboard,
            StoredWindowKind::Player => WindowKind::Player,
            StoredWindowKind::Library => WindowKind::Library,
            StoredWindowKind::Midi => {
                WindowKind::Midi(self.view.as_deref().and_then(|view| view.parse().ok()))
            }
            StoredWindowKind::MidiMapping => {
                WindowKind::MidiMapping(self.view.as_deref()?.parse().ok()?)
            }
            StoredWindowKind::MidiMonitor => {
                WindowKind::MidiMonitor(self.view.as_deref().and_then(|view| view.parse().ok()))
            }
            StoredWindowKind::Controllers => {
                WindowKind::Controllers(self.view.as_deref().and_then(|view| view.parse().ok()))
            }
            StoredWindowKind::Raw => WindowKind::Raw(self.raw.unwrap_or(api::RawTarget::Global)),
            StoredWindowKind::Rules => WindowKind::Rules(rules_filter(
                self.link.and_then(|id| id.parse::<GraphLinkId>().ok()),
                self.node.and_then(|id| id.parse::<GlobalId>().ok()),
                self.end.and_then(|end| end.parse().ok()),
                self.channel,
                self.port.and_then(|id| id.parse().ok()).unwrap_or_default(),
            )),
            StoredWindowKind::GraphInputs => WindowKind::Routing(RoutingFilter::port(
                Direction::Input,
                self.port.and_then(|id| id.parse().ok()).unwrap_or_default(),
            )),
            StoredWindowKind::GraphOutputs => WindowKind::Routing(RoutingFilter::port(
                Direction::Output,
                self.port.and_then(|id| id.parse().ok()).unwrap_or_default(),
            )),
            StoredWindowKind::Routing => {
                WindowKind::Routing(self.filter.unwrap_or_default().into_filter())
            }
            StoredWindowKind::PortPlugins | StoredWindowKind::BusPlugins => return None,
            StoredWindowKind::PortPlugin => {
                let id = self.view.as_deref()?.parse().ok()?;
                let plugin = self.plugin.as_deref()?.parse().ok()?;
                WindowKind::Plugin(ChainHost::Port { id }, plugin)
            }
            StoredWindowKind::BusPlugin => {
                let id = self.view.as_deref()?.parse().ok()?;
                let plugin = self.plugin.as_deref()?.parse().ok()?;
                WindowKind::Plugin(ChainHost::Bus { id }, plugin)
            }
        };

        let default = id.default_ui();
        let viewport = viewport_size();

        Some(Window {
            kind: id,
            ui: WinUi {
                floating: self.floating,
                dock: self.dock,
                region: self.region.and_then(|region| region.parse().ok()),
                maximized: self.maximized,
                x: finite_or(self.x, default.x),
                y: finite_or(self.y, default.y),
                width: finite_or(self.width, default.width),
                height: finite_or(self.height, default.height),
                sized: self.sized,
                share: self
                    .share
                    .filter(|share| share.is_finite())
                    .map(|share| share.clamp(MIN_STACK_PERCENT, 100.0 - MIN_STACK_PERCENT)),
                dock_order: self.dock_order,
                z: self.z,
                arranged: self.arranged,
                section: self.section.map(StoredSection::into_section),
                toggled: self.toggled.into_iter().map(GlobalId::new).collect(),
                settings_tab: self.settings_tab,
                settings_device: None,
                config_target: self.config_target.and_then(StoredConfigTarget::into_target),
                session_target: self.session_target.and_then(|id| id.parse().ok()),
                playlist: self
                    .playlist
                    .iter()
                    .filter_map(|id| id.parse().ok())
                    .collect(),
                play_through: self.play_through.unwrap_or(true),
                playlist_hidden: self.playlist_hidden,
                player_item: self.player_item.and_then(|id| id.parse().ok()),
                player_target: self.player_target,
                player_feed: self.player_feed,
                routing_kinds: self.routing_kinds,
                routing_open: self.routing_open,
                dsp_view: self.dsp_view,
                rta_attack: self.rta_attack,
                rta_release: self.rta_release,
                rta_hidden: self.rta_hidden,
                rta_view: self.rta_view,
                rta_split: self.rta_split,
            }
            .contained(viewport),
            open,
        })
    }
}

/// Which links a stored rules window was showing, read back from the ways it
/// can be narrowed. An identifier that no longer parses leaves the window
/// showing everything rather than failing the load.
fn rules_filter(
    link: Option<GraphLinkId>,
    node: Option<GlobalId>,
    end: Option<api::crossing::Endpoints>,
    channel: Option<u32>,
    port: api::PortId,
) -> RulesFilter {
    if let Some(link) = link {
        return RulesFilter::Link(link);
    }

    if let Some(end) = end
        && !port.is_empty()
    {
        return RulesFilter::Crossing { port, channel, end };
    }

    if let Some(node) = node {
        return RulesFilter::Device(node);
    }

    RulesFilter::port(port)
}

/// The workspace as it is applied: every window it holds, and what belongs to
/// the room rather than to anything in it.
#[derive(Debug, PartialEq)]
pub(super) struct DecodedLayout {
    pub(super) windows: HashMap<api::WindowId, Window>,
    pub(super) dock_widths: [f64; 2],
}

impl DecodedLayout {
    /// The workspace as it ships, for a machine that is what it is.
    pub(super) fn shipped(satellite: bool) -> Self {
        let windows = match satellite {
            false => HashMap::from([(
                api::WindowId::new(1),
                Window::opened(WindowKind::Mix(FIRST_VIEW)),
            )]),
            true => HashMap::from([(
                api::WindowId::new(1),
                Window::opened(WindowKind::Routing(RoutingFilter::default())),
            )]),
        };

        Self {
            windows,
            dock_widths: [DEFAULT_DOCK_PERCENT; 2],
        }
    }
}

impl Default for DecodedLayout {
    fn default() -> Self {
        Self::shipped(false)
    }
}

/// Whether this session has been arranged. Nothing else is in the row; see
/// [`StoredLayout`].
pub(super) fn decode_layout(value: &api::Value) -> bool {
    value
        .decode::<StoredLayout>()
        .is_some_and(|layout| layout.version == LAYOUT_VERSION)
}

pub(super) fn encode_layout() -> Option<api::Value> {
    api::value_of(&StoredLayout {
        version: LAYOUT_VERSION,
    })
}

pub(super) fn decode_window(value: &api::Value) -> Option<Window> {
    value.decode::<StoredWindow>()?.into_window()
}

/// Whether a window is on screen because something else says so, rather than
/// because it was opened.
pub(super) fn derived_presence(kind: WindowKind) -> bool {
    matches!(kind, WindowKind::Rta)
}
