//! A small window manager for the app's workspace, modelled on the X32's
//! on-screen display area.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use api::{
    BusId, ChainHost, Direction, GlobalId, PluginId, PortId, SampleTarget, SessionId, SnippetId,
};
use musli_web::web03::prelude::*;
use sockel::{Align, ClusterProps, Gap, Justify, stack};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{HtmlElement, MouseEvent};
use yew::prelude::*;

use crate::class;
#[cfg(test)]
use crate::components::FIRST_VIEW;
use crate::components::controllers;
use crate::components::{
    ASKING_TIMEOUT_MS, AnalyzerConfig, Ask, Attack, BarHost, Config, ConfigTarget, Confirm,
    ControlList, Controllers, Dsp, DspView, Feeding, Flow, InlineToggle, Inspector, Keyboard,
    Levels, Library, Logs, MeterConfig, MidiMappingConfig, MidiMappings, MidiMonitor, Mix,
    MixSettings, MixView, MixViewId, Plugins, Raw, RelatedItem, RelatedToolbar, Release, Routing,
    Rta, RtaView, Rules, Section, SessionConfig, Settings, SettingsTab, StripKey, Surface,
    SurfaceId, SurfaceSettings, SurfaceView, Tracks, Waveform, continuation_from, continues,
    fraction_of, menu_key, nodes, player_choices, resolved, timecode,
};
use crate::ctx::link_ctx;
use crate::error::{Error, ErrorSink};
use crate::l10n::{Phrases, args};
use crate::state::{
    Change, Global, GlobalSamples, Listener, Peaks, PeaksTail, Recording, player_target,
};
use crate::theme::ThemeConfig;
use crate::toolbar::ToolbarConfig;
use crate::ui::{ContextMenu, SizeWatch, Ticker, now_ms};

/// Identifies a managed window. Add a variant here (plus its presence rule and
/// content in [`WindowManager::view`]) to host another panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum WindowKind {
    Mix(MixViewId),
    MixSettings(MixViewId),
    Surface(SurfaceId),
    SurfaceSettings(SurfaceId),
    Tracks,
    Rta,
    Plugin(ChainHost, PluginId),
    Routing(RoutingFilter),
    Settings,
    Inspector,
    Controls,
    Rules(RulesFilter),
    Config,
    Raw(api::RawTarget),
    Dsp,
    Logs,
    Midi(Option<api::ControllerId>),
    MidiMapping(api::MidiBindingId),
    MidiMonitor(Option<api::MidiSubject>),
    Controllers(Option<api::ControllerId>),
    Keyboard,
    Session,
    Player,
    Library,
    Levels,
}

mod routing;
pub(crate) use routing::{
    Opened, RoutingAxis, RoutingEnd, RoutingFilter, RoutingKind, RoutingKinds, RoutingOrigin,
    RoutingSignal, RulesFilter, direction_icon, graph_end_name,
};
use routing::{raw_subject, raw_token};

mod stored_layout;
#[cfg(test)]
use stored_layout::WINDOW_VERSION;
use stored_layout::{
    DecodedLayout, LAYOUT_KEY, LAYOUT_SCOPE, StoredWindow, decode_layout, decode_window,
    derived_presence, encode_layout,
};

mod geometry;
#[cfg(test)]
use geometry::MIN_STACK_PERCENT;
use geometry::{
    Aim, DEFAULT_DOCK_PERCENT, DOCK_EDGE, DRAG_THRESHOLD, DockResize, DockSide, DockTarget, Drag,
    DragFrom, DragLayout, DragRect, EMPTY_DOCK_EDGE, FIRST_FLOAT_SHARE, Group, MIDDLE_BUTTON,
    MIN_DOCK_WIDTH, MIN_FLOATING_HEIGHT, MIN_FLOATING_WIDTH, Resize, ResizeEdges, SECONDARY_BUTTON,
    StackResize, Windows, bring_to_front, decode_dock, dock_insertion_index, dock_window_at,
    docked_ids, encode_dock, new_window_id, order_in_stack, resized_dock, resized_stack,
    sort_for_render, stack_shares, too_narrow_for_docks, viewport_size,
};

mod layout;

mod tab_fit;
use tab_fit::TabRow;

mod player;
pub(crate) use player::PlayerItem;
use player::{PlayerMenu, PlayerOpen};

mod player_waveform;

mod render;

/// What a press is asking of a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Press {
    Toggle,
    Show,
    Close,
    ShowConfig(ConfigTarget),
    ShowSession(SessionId),
    Inspect(Inspecting),
    ShowDevice(Rc<str>),
    ShowPlayer(PlayerItem),
    AddToPlaylist(PlayerItem),
    ShowLog(u64),
    ShowHistory(api::RecordingId),
    Retarget(WindowKind),
}

/// What the inspector was asked to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Inspecting {
    Object(GlobalId),
    Rule(Rc<str>),
}

/// Which of the deliberately-opened windows are open, and how to open one.
///
/// Shared behind an `Rc`, so the many component messages that carry one stay
/// small.
#[derive(Clone, PartialEq)]
pub(crate) struct OpenWindows(Rc<OpenState>);

impl std::ops::Deref for OpenWindows {
    type Target = OpenState;

    #[inline]
    fn deref(&self) -> &OpenState {
        &self.0
    }
}

#[derive(PartialEq)]
pub(crate) struct OpenState {
    open: Rc<BTreeSet<WindowKind>>,
    revision: u64,
    config: Option<ConfigTarget>,
    session: Option<SessionId>,
    inspect: Option<(Inspecting, u64)>,
    device: Option<Rc<str>>,
    player: Option<(PlayerItem, u64)>,
    playlist_add: Option<(PlayerItem, u64)>,
    log_jump: Option<(u64, u64)>,
    history: Option<(api::RecordingId, u64)>,
    retarget: Option<Rc<(WindowKind, WindowKind)>>,
    shown: Option<WindowKind>,
    press: Callback<(WindowKind, Press)>,
    set: Callback<Rc<BTreeSet<WindowKind>>>,
}

impl OpenWindows {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        open: Rc<BTreeSet<WindowKind>>,
        revision: u64,
        config: Option<ConfigTarget>,
        session: Option<SessionId>,
        inspect: Option<(Inspecting, u64)>,
        device: Option<Rc<str>>,
        player: Option<(PlayerItem, u64)>,
        playlist_add: Option<(PlayerItem, u64)>,
        log_jump: Option<(u64, u64)>,
        history: Option<(api::RecordingId, u64)>,
        retarget: Option<Rc<(WindowKind, WindowKind)>>,
        shown: Option<WindowKind>,
        press: Callback<(WindowKind, Press)>,
        set: Callback<Rc<BTreeSet<WindowKind>>>,
    ) -> Self {
        Self(Rc::new(OpenState {
            open,
            revision,
            config,
            session,
            inspect,
            device,
            player,
            playlist_add,
            log_jump,
            history,
            retarget,
            shown,
            press,
            set,
        }))
    }

    /// Nothing open, nothing wired - what a component with no provider above it
    /// gets instead of panicking. See `crate::ctx`.
    pub(crate) fn detached() -> Self {
        Self::new(
            Rc::new(BTreeSet::new()),
            0,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Callback::noop(),
            Callback::noop(),
        )
    }

    /// The window the last press asked to see. See [`Self::shown`].
    #[inline]
    fn asked_for(&self) -> Option<WindowKind> {
        self.shown
    }

    /// Make any press on a window, for a caller that already knows which.
    #[inline]
    fn press(&self, id: WindowKind, press: Press) {
        if matches!(press, Press::Show) {
            self.show(id);
            return;
        }

        self.press.emit((id, press));
    }

    /// Replace one window with another, in its place. See [`Press::Retarget`].
    #[inline]
    pub(crate) fn retarget(&self, from: WindowKind, to: WindowKind) {
        if from != to {
            self.press.emit((from, Press::Retarget(to)));
        }
    }

    /// What the last press replaced, for whoever has to move the box.
    #[inline]
    fn retargeted(&self) -> Option<(WindowKind, WindowKind)> {
        self.retarget.as_deref().copied()
    }

    /// Open a window, or close it if it is already open.
    #[inline]
    pub(crate) fn toggle_window(&self, id: WindowKind) {
        self.press.emit((id, Press::Toggle));
    }

    /// Open a window, whatever it was doing.
    #[inline]
    pub(crate) fn show(&self, id: WindowKind) {
        if let Some(open) = self
            .open
            .iter()
            .copied()
            .find(|open| *open != id && open.same_window(id))
        {
            self.retarget(open, id);
            return;
        }

        self.press.emit((id, Press::Show));
    }

    /// Whether the window that would show this is open, whatever part of the
    /// thing it is currently showing.
    #[inline]
    pub(crate) fn showing(&self, id: WindowKind) -> bool {
        self.open.iter().any(|open| open.same_window(id))
    }

    /// Put a window away. See [`Press::Close`].
    #[inline]
    pub(crate) fn close(&self, id: WindowKind) {
        self.press.emit((id, Press::Close));
    }

    /// Open one effect's own window.
    #[inline]
    pub(crate) fn open_at(&self, host: ChainHost, plugin_id: PluginId) {
        self.show(WindowKind::Plugin(host, plugin_id));
    }

    /// Show the routes through one part of the graph.
    #[inline]
    pub(crate) fn show_routing(&self, filter: RoutingFilter) {
        self.show(WindowKind::Routing(filter));
    }

    /// Aim the edit window at one strip, opening it if it is not up.
    #[inline]
    pub(crate) fn edit(&self, target: ConfigTarget) {
        self.press
            .emit((WindowKind::Config, Press::ShowConfig(target)));
    }

    /// The strip the edit window was last asked to work on.
    #[inline]
    fn config_of(&self) -> Option<ConfigTarget> {
        self.config
    }

    /// Aim the session window at one session, opening it if it is not up.
    #[inline]
    pub(crate) fn edit_session(&self, session_id: SessionId) {
        self.press
            .emit((WindowKind::Session, Press::ShowSession(session_id)));
    }

    /// The session the session window was last asked to name.
    #[inline]
    fn session_of(&self) -> Option<SessionId> {
        self.session
    }

    /// Play one take, opening the player window if it is not up. Which
    /// channel it plays into is the player's own business -- see
    /// [`WindowManager::effective_player_target`] -- not something a caller
    /// chooses.
    #[inline]
    pub(crate) fn play(&self, snippet_id: SnippetId) {
        self.press.emit((
            WindowKind::Player,
            Press::ShowPlayer(PlayerItem::Take(snippet_id)),
        ));
    }

    /// Play one recording straight from the library, opening the player
    /// window if it is not up. Where it plays into is the player's business,
    /// the same as for a take.
    #[inline]
    pub(crate) fn play_recording(&self, recording_id: api::RecordingId) {
        self.press.emit((
            WindowKind::Player,
            Press::ShowPlayer(PlayerItem::Recording(recording_id)),
        ));
    }

    /// Put one take on the player's playlist and show the player, without
    /// loading anything into it.
    #[inline]
    pub(crate) fn add_to_playlist(&self, snippet_id: SnippetId) {
        self.press.emit((
            WindowKind::Player,
            Press::AddToPlaylist(PlayerItem::Take(snippet_id)),
        ));
    }

    /// Put one library recording on the player's playlist and show the player,
    /// without loading anything into it.
    #[inline]
    pub(crate) fn add_recording_to_playlist(&self, recording_id: api::RecordingId) {
        self.press.emit((
            WindowKind::Player,
            Press::AddToPlaylist(PlayerItem::Recording(recording_id)),
        ));
    }

    /// What was last asked to be added to the playlist, and which press asked.
    #[inline]
    fn playlist_add_of(&self) -> Option<(PlayerItem, u64)> {
        self.playlist_add
    }

    /// What the player window was last asked to play, and which press asked,
    /// so the same request is acted on once rather than again on every later
    /// change to the open windows.
    #[inline]
    fn player_of(&self) -> Option<(PlayerItem, u64)> {
        self.player
    }

    /// Show one graph object in the inspector, opening it if it is not up.
    #[inline]
    pub(crate) fn inspect(&self, id: GlobalId) {
        self.press(
            WindowKind::Inspector,
            Press::Inspect(Inspecting::Object(id)),
        );
    }

    /// Narrow the inspector to what one rule catches, opening it if it is not
    /// up.
    #[inline]
    pub(crate) fn inspect_rule(&self, rule: impl Into<Rc<str>>) {
        self.press(
            WindowKind::Inspector,
            Press::Inspect(Inspecting::Rule(rule.into())),
        );
    }

    /// What the inspector was last asked to show.
    #[inline]
    fn inspecting(&self) -> Option<(Inspecting, u64)> {
        self.inspect.clone()
    }

    /// Open the Logs window scrolled to one row, the way the toolbar's error
    /// mark reaches the line it stands for.
    #[inline]
    pub(crate) fn jump_to_log(&self, seq: u64) {
        self.press.emit((WindowKind::Logs, Press::ShowLog(seq)));
    }

    /// The row the Logs window was last asked to jump to, and which press
    /// asked, so the same jump is acted on once rather than again on every
    /// later change to the open windows.
    #[inline]
    fn log_jump_of(&self) -> Option<(u64, u64)> {
        self.log_jump
    }

    /// The recording whose history was last requested, and the press revision.
    pub(crate) fn history_of(&self) -> Option<(api::RecordingId, u64)> {
        self.history
    }

    /// Open Library and select one recording's history.
    pub(crate) fn show_history(&self, recording_id: api::RecordingId) {
        self.press
            .emit((WindowKind::Library, Press::ShowHistory(recording_id)));
    }

    /// Show one device's settings, opening the window if it is not up.
    #[inline]
    pub(crate) fn configure_device(&self, device: &str) {
        self.press
            .emit((WindowKind::Settings, Press::ShowDevice(Rc::from(device))));
    }

    /// Which device the settings window was last asked to configure.
    #[inline]
    fn device_of(&self) -> Option<Rc<str>> {
        self.device.clone()
    }

    #[inline]
    pub(crate) fn contains(&self, id: WindowKind) -> bool {
        self.open.contains(&id)
    }

    /// Make the open windows match a saved layout exactly.
    fn set_open(&self, open: BTreeSet<WindowKind>) {
        self.set.emit(Rc::new(open));
    }

    #[inline]
    fn persistence_revision(&self) -> u64 {
        self.revision
    }

    #[inline]
    fn open_windows(&self) -> &BTreeSet<WindowKind> {
        &self.open
    }
}

impl WindowKind {
    /// Where a window starts life, and the box it is given the first time it is
    /// popped out. Per kind, since one size suits none of them.
    fn default_ui(self) -> WinUi {
        let (width, height) = match self {
            WindowKind::Settings => (768.0, 672.0),
            WindowKind::Config => (520.0, 640.0),
            WindowKind::Session => (480.0, 560.0),
            WindowKind::Dsp => (480.0, 640.0),
            WindowKind::Mix(_) => (1024.0, 720.0),
            WindowKind::Surface(_) => (720.0, 560.0),
            WindowKind::MixSettings(_) | WindowKind::SurfaceSettings(_) => (480.0, 400.0),
            WindowKind::Routing(_) => (1024.0, 640.0),
            WindowKind::Rules(_) => (640.0, 640.0),
            WindowKind::Inspector => (560.0, 720.0),
            WindowKind::Controls => (560.0, 720.0),
            WindowKind::Logs => (896.0, 560.0),
            WindowKind::Keyboard => (720.0, 280.0),
            WindowKind::Midi(..) => (896.0, 480.0),
            WindowKind::MidiMapping(_) => (480.0, 640.0),
            WindowKind::MidiMonitor(..) => (896.0, 640.0),
            WindowKind::Controllers(..) => (720.0, 560.0),
            WindowKind::Raw(_) => (672.0, 720.0),
            WindowKind::Rta => (672.0, 608.0),
            WindowKind::Tracks => (1024.0, 480.0),
            WindowKind::Plugin(..) => (560.0, 608.0),
            WindowKind::Player => (480.0, 512.0),
            WindowKind::Library => (720.0, 560.0),
            WindowKind::Levels => (360.0, 560.0),
        };

        WinUi {
            dock: self.default_dock(),
            width,
            height,
            ..WinUi::default()
        }
    }

    /// A stable identity for the virtual DOM.
    fn key(self) -> AttrValue {
        match self {
            WindowKind::Mix(view) => AttrValue::from(format!("mix:{view}")),
            WindowKind::MixSettings(view) => AttrValue::from(format!("mix-settings:{view}")),
            WindowKind::Surface(id) => AttrValue::from(format!("surface:{id}")),
            WindowKind::SurfaceSettings(id) => AttrValue::from(format!("surface-settings:{id}")),
            WindowKind::Rta => AttrValue::Static("rta"),
            WindowKind::Tracks => AttrValue::Static("tracks"),
            WindowKind::Settings => AttrValue::Static("settings"),
            WindowKind::Config => AttrValue::Static("config"),
            WindowKind::Session => AttrValue::Static("session"),
            WindowKind::Rules(RulesFilter::All) => AttrValue::Static("rules"),
            WindowKind::Rules(RulesFilter::Port(port)) => {
                AttrValue::from(format!("rules:port:{port}"))
            }
            WindowKind::Rules(RulesFilter::Link(link)) => {
                AttrValue::from(format!("rules:link:{link}"))
            }
            WindowKind::Rules(RulesFilter::Device(node)) => {
                AttrValue::from(format!("rules:device:{node}"))
            }
            WindowKind::Rules(RulesFilter::Crossing { port, channel, end }) => {
                let channel = channel.map_or_else(|| "all".to_owned(), |c| c.to_string());
                AttrValue::from(format!("rules:crossing:{port}:{channel}:{end}"))
            }
            WindowKind::Inspector => AttrValue::Static("inspector"),
            WindowKind::Controls => AttrValue::Static("controls"),
            WindowKind::Logs => AttrValue::Static("logs"),
            WindowKind::Keyboard => AttrValue::Static("keyboard"),
            WindowKind::Player => AttrValue::Static("player"),
            WindowKind::Library => AttrValue::Static("library"),
            WindowKind::Levels => AttrValue::Static("levels"),
            WindowKind::Midi(..) => AttrValue::Static("midi"),
            WindowKind::MidiMapping(id) => AttrValue::from(format!("midi-mapping:{id}")),
            WindowKind::MidiMonitor(..) => AttrValue::Static("midi-monitor"),
            WindowKind::Controllers(..) => AttrValue::Static("controllers"),
            WindowKind::Raw(target) => AttrValue::from(format!("raw:{}", raw_token(target))),
            WindowKind::Dsp => AttrValue::Static("dsp"),
            WindowKind::Routing(filter) => {
                AttrValue::from(format!("routing:{}:{}", filter.from, filter.to))
            }
            WindowKind::Plugin(ChainHost::Port { id }, plugin) => {
                AttrValue::from(format!("plugin:port:{id}:{plugin}"))
            }
            WindowKind::Plugin(ChainHost::Bus { id }, plugin) => {
                AttrValue::from(format!("plugin:bus:{id}:{plugin}"))
            }
        }
    }

    /// The same window showing everything, when this one is showing a part.
    fn unfiltered(self) -> Option<Self> {
        match self {
            WindowKind::Routing(filter) if filter != RoutingFilter::default() => {
                Some(WindowKind::Routing(RoutingFilter::default()))
            }
            WindowKind::Rules(rules) if rules != RulesFilter::All => {
                Some(WindowKind::Rules(RulesFilter::All))
            }
            WindowKind::Raw(target) if target != api::RawTarget::Global => {
                Some(WindowKind::Raw(api::RawTarget::Global))
            }
            WindowKind::Midi(Some(_)) => Some(WindowKind::Midi(None)),
            WindowKind::MidiMonitor(Some(_)) => Some(WindowKind::MidiMonitor(None)),
            WindowKind::Controllers(Some(_)) => Some(WindowKind::Controllers(None)),
            _ => None,
        }
    }

    /// Whether two of these are the same window showing something else.
    fn same_window(self, other: Self) -> bool {
        match (self, other) {
            (WindowKind::Routing(_), WindowKind::Routing(_)) => true,
            (WindowKind::Rules(_), WindowKind::Rules(_)) => true,
            (WindowKind::Raw(_), WindowKind::Raw(_)) => true,
            (WindowKind::Midi(_), WindowKind::Midi(_)) => true,
            (WindowKind::MidiMonitor(_), WindowKind::MidiMonitor(_)) => true,
            (WindowKind::Controllers(_), WindowKind::Controllers(_)) => true,
            (a, b) => a == b,
        }
    }

    /// Whether a window nobody has arranged opens floating on its own instead
    /// of into its dock. Only the take player does: opened into a dock it
    /// joins whatever already stands there as one more tab, and a thing you
    /// listen through and put away again reads as part of that window.
    fn opens_floating(self) -> bool {
        matches!(self, WindowKind::Player)
    }

    /// The dock a window belongs to when it is docked.
    fn default_dock(self) -> DockSide {
        match self {
            WindowKind::Mix(_)
            | WindowKind::Surface(_)
            | WindowKind::Routing(_)
            | WindowKind::Rules(_)
            | WindowKind::Tracks
            | WindowKind::Logs
            | WindowKind::Midi(..)
            | WindowKind::MidiMonitor(..)
            | WindowKind::Controllers(..) => DockSide::Center,
            _ => DockSide::Right,
        }
    }

    /// The icon this window wears wherever it is named: in its own titlebar, on
    /// its tab, and on the toolbar button that opens it.
    pub(crate) fn icon(self) -> &'static str {
        match self {
            WindowKind::Mix(_) => "adjustments-vertical",
            WindowKind::MixSettings(_) => "cog-6-tooth",
            WindowKind::Surface(_) => "squares-2x2",
            WindowKind::SurfaceSettings(_) => "cog-6-tooth",
            WindowKind::Rta => "chart-bar",
            WindowKind::Tracks => "film",
            WindowKind::Config => "adjustments-vertical",
            WindowKind::Dsp => "cpu-chip",
            WindowKind::Session => "identification",
            WindowKind::Rules(_) => "bolt",
            WindowKind::Inspector => "list-bullet",
            WindowKind::Controls => "queue-list",
            WindowKind::Logs => "document-text",
            WindowKind::Keyboard => "musical-note",
            WindowKind::Player => "play",
            WindowKind::Library => "rectangle-stack",
            WindowKind::Levels => "signal",
            WindowKind::Midi(..) => "musical-note",
            WindowKind::MidiMapping(_) => "adjustments-horizontal",
            WindowKind::MidiMonitor(..) => "signal",
            WindowKind::Controllers(..) => "adjustments-horizontal",
            WindowKind::Raw(_) => "circle-stack",
            WindowKind::Plugin(..) => "puzzle-piece",
            WindowKind::Routing(_) => "arrows-right-left",
            WindowKind::Settings => "cog-6-tooth",
        }
    }

    /// The title shown in the window's titlebar.
    fn title(self, global: &Global, l10n: &Phrases) -> AttrValue {
        match self {
            WindowKind::Mix(_) => l10n.text("window-mix").into(),
            WindowKind::MixSettings(_) => l10n.text("window-mix-settings").into(),
            WindowKind::Surface(_) => l10n.text("window-surface").into(),
            WindowKind::SurfaceSettings(_) => l10n.text("window-surface-settings").into(),
            WindowKind::Rta => l10n.text("window-rta").into(),
            WindowKind::Tracks => l10n.text("window-tracks").into(),
            WindowKind::Settings => l10n.text("window-settings").into(),
            WindowKind::Config => l10n.text("window-config").into(),
            WindowKind::Dsp => l10n.text("window-dsp").into(),
            WindowKind::Session => l10n.text("window-session").into(),
            WindowKind::Inspector => l10n.text("window-inspector").into(),
            WindowKind::Controls => l10n.text("window-controls").into(),
            WindowKind::Logs => l10n.text("window-logs").into(),
            WindowKind::Keyboard => l10n.text("window-keyboard").into(),
            WindowKind::Player => l10n.text("tracks-take-player").into(),
            WindowKind::Library => l10n.text("window-library").into(),
            WindowKind::Levels => l10n.text("window-levels").into(),
            WindowKind::Midi(..) => l10n.text("window-midi").into(),
            WindowKind::MidiMapping(_) => l10n.text("window-midi-mapping").into(),
            WindowKind::MidiMonitor(..) => l10n.text("window-midi-monitor").into(),
            WindowKind::Controllers(..) => l10n.text("window-controllers").into(),
            WindowKind::Raw(target) => match raw_subject(target, global, l10n) {
                Some(name) => AttrValue::from(l10n.msg("window-raw-of", &args([("name", name)]))),
                None => l10n.text("window-raw").into(),
            },
            WindowKind::Rules(rules) => {
                let (key, port) = match rules {
                    RulesFilter::All => return l10n.text("window-rules").into(),
                    RulesFilter::Port(port) => ("window-rules-port", port),
                    RulesFilter::Device(node) => {
                        let nodes = global.graph_nodes().borrow();

                        let Some(name) = nodes.get(&node).and_then(|node| node.name()) else {
                            return l10n.text("window-rules").into();
                        };

                        return AttrValue::from(
                            l10n.msg("window-rules-device", &args([("name", name)])),
                        );
                    }
                    RulesFilter::Link(link) => {
                        let links = global.graph_links().borrow();

                        let Some(gl) = links.get(&link) else {
                            return l10n.text("window-rules").into();
                        };

                        ("window-rules-link", gl.port)
                    }
                    RulesFilter::Crossing { port, end, .. } => {
                        let ports = global.ports().borrow();

                        let (Some(port), Some(device)) =
                            (ports.get(&port), graph_end_name(global, end))
                        else {
                            return l10n.text("window-rules").into();
                        };

                        return AttrValue::from(l10n.msg(
                            "window-rules-crossing",
                            &args([("device", device), ("name", port.name.clone())]),
                        ));
                    }
                };

                let ports = global.ports().borrow();

                let Some(port) = ports.get(&port) else {
                    return removed(l10n, "config-noun-port");
                };

                AttrValue::from(l10n.msg(key, &args([("name", port.name.as_str())])))
            }
            WindowKind::Routing(filter) => {
                if let Some((host, plugin_id)) = filter.effect {
                    let plugins = global.plugins().borrow();

                    let Some(plugin) = plugins.chain(host).iter().find(|p| p.id == plugin_id)
                    else {
                        return l10n.text("window-fx-plugin-gone").into();
                    };

                    let name = match host {
                        ChainHost::Port { id } => {
                            let ports = global.ports().borrow();
                            ports.get(&id).map(|p| p.name.clone()).unwrap_or_default()
                        }
                        ChainHost::Bus { id } => {
                            let buses = global.buses().borrow();
                            buses.get(&id).map(|b| b.name.clone()).unwrap_or_default()
                        }
                    };

                    return AttrValue::from(l10n.msg(
                        "window-routing-effect",
                        &args([("kind", plugin.title(l10n).to_string()), ("host", name)]),
                    ));
                }

                if let Some(host) = filter.chain {
                    let (name, noun) = match host {
                        ChainHost::Port { id } => (
                            global.ports().borrow().get(&id).map(|p| p.name.clone()),
                            "config-noun-port",
                        ),
                        ChainHost::Bus { id } => (
                            global.buses().borrow().get(&id).map(|b| b.name.clone()),
                            "config-noun-bus",
                        ),
                    };

                    let Some(name) = name else {
                        return removed(l10n, noun);
                    };

                    return AttrValue::from(
                        l10n.msg("window-routing-chain", &args([("host", name)])),
                    );
                }

                if let Some(bus_id) = filter.from.to_bus().or_else(|| filter.to.to_bus()) {
                    let buses = global.buses().borrow();

                    let Some(bus) = buses.get(&bus_id) else {
                        return removed(l10n, "config-noun-bus");
                    };

                    return AttrValue::from(
                        l10n.msg("window-routing-bus", &args([("name", bus.name.as_str())])),
                    );
                }

                let port = [
                    (Direction::Input, filter.from.to_port()),
                    (Direction::Output, filter.to.to_port()),
                ]
                .into_iter()
                .find(|(_, id)| !id.is_empty());

                let Some((direction, port_id)) = port else {
                    return l10n.text("window-routing").into();
                };

                let ports = global.ports().borrow();

                let Some(name) = ports.get(&port_id).map(|p| p.name.as_str()) else {
                    return removed(l10n, "config-noun-port");
                };

                AttrValue::from(l10n.msg(
                    "window-routing-port",
                    &args([
                        ("direction", l10n.text(direction.long()).to_string()),
                        ("name", name.to_owned()),
                    ]),
                ))
            }
            WindowKind::Plugin(host, plugin_id) => {
                let plugins = global.plugins().borrow();

                let Some(plugin) = plugins.chain(host).iter().find(|p| p.id == plugin_id) else {
                    return l10n.text("window-fx-plugin-gone").into();
                };

                let name = match host {
                    ChainHost::Port { id } => {
                        let ports = global.ports().borrow();
                        ports.get(&id).map(|p| p.name.clone()).unwrap_or_default()
                    }
                    ChainHost::Bus { id } => {
                        let buses = global.buses().borrow();
                        buses.get(&id).map(|b| b.name.clone()).unwrap_or_default()
                    }
                };

                AttrValue::from(l10n.msg(
                    "window-fx-plugin",
                    &args([("kind", plugin.title(l10n).to_string()), ("name", name)]),
                ))
            }
        }
    }
}

/// Whether a changed setting is one the workspace is read from: its layout,
/// a window or a dock. Every other setting (a Library's selection, say) leaves
/// the windows as they are.
fn shapes_workspace(change: &Change<api::ConfigKey>) -> bool {
    match change {
        Change::All => true,
        Change::One(key) => {
            *key == LAYOUT_KEY || api::window_of(key).is_some() || api::dock_of(key).is_some()
        }
    }
}

/// The title of a window whose subject has been removed, named by `noun`.
fn removed(l10n: &Phrases, noun: &str) -> AttrValue {
    AttrValue::from(l10n.msg(
        "window-config-gone",
        &args([("noun", l10n.text(noun).to_string())]),
    ))
}

/// Per-window view state: where the window currently lives.
#[derive(Debug, Clone, PartialEq)]
struct WinUi {
    floating: bool,
    dock: DockSide,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    sized: bool,
    region: Option<api::RegionId>,
    share: Option<f64>,
    maximized: bool,
    dock_order: u32,
    z: u32,
    arranged: bool,
    section: Option<Section>,
    toggled: BTreeSet<GlobalId>,
    settings_tab: SettingsTab,
    settings_device: Option<Rc<str>>,
    config_target: Option<ConfigTarget>,
    session_target: Option<SessionId>,
    /// The takes and recordings listed in the player's playlist, in the order
    /// they were added. One that has since gone keeps its place until it is
    /// removed.
    playlist: Vec<PlayerItem>,
    /// Whether the player goes on to the playlist's next row when what is
    /// loaded plays to its end, rather than stopping there. On unless
    /// somebody switches it off.
    play_through: bool,
    /// Whether the player window keeps its playlist out of sight.
    playlist_hidden: bool,
    /// **What the player has open, for the rest of the session and across a
    /// reload.** Persisted and synchronized the same way `playlist` and
    /// `play_through` already are, so every view sharing this desk session
    /// agrees on the current recording/take, its destination and its feed
    /// rather than each tab holding its own. Restoring a view from this reads
    /// the still-running server-side player back (a poll, not a fresh load),
    /// so mounting or reloading a view never itself unloads or restarts
    /// playback; see [`WindowManager::restore_player`].
    player_item: Option<PlayerItem>,
    /// The channel the take player is pointed at, or was last pointed at by
    /// hand. Not the track's own config -- a track already has
    /// `playback_insertion` and `feed`, and this is neither: it is a property
    /// of the player window itself. Left in place (never cleared) once its
    /// channel is gone -- a lookup against it just falls through to whatever
    /// the player would have opened on anyway.
    player_target: Option<api::TrackTarget>,
    /// The insertion point playback is fed into `player_target`'s chain at.
    /// [`api::Insertion::Unknown`] until somebody chooses one, so a fresh load
    /// takes the desk's own default rather than carrying a choice nobody made.
    /// That sentinel is also `Insertion`'s own `Default`, which is what lets a
    /// stored row leave the field out and still come back as "nobody chose".
    player_feed: api::Insertion,
    routing_kinds: RoutingKinds,
    routing_open: BTreeSet<Opened>,
    dsp_view: DspView,
    rta_attack: Attack,
    rta_release: Release,
    rta_hidden: BTreeSet<SampleTarget>,
    rta_view: RtaView,
    rta_split: Option<f64>,
}

impl Default for WinUi {
    fn default() -> Self {
        Self {
            floating: false,
            dock: DockSide::Right,
            x: 96.0,
            y: 96.0,
            width: 672.0,
            height: 608.0,
            sized: false,
            region: None,
            share: None,
            maximized: false,
            dock_order: 0,
            z: 0,
            arranged: false,
            section: None,
            toggled: BTreeSet::new(),
            settings_tab: SettingsTab::default(),
            settings_device: None,
            config_target: None,
            session_target: None,
            playlist: Vec::new(),
            play_through: true,
            playlist_hidden: false,
            player_item: None,
            player_target: None,
            player_feed: api::Insertion::Unknown,
            routing_kinds: RoutingKinds::default(),
            routing_open: BTreeSet::new(),
            dsp_view: DspView::default(),
            rta_attack: Attack::default(),
            rta_release: Release::default(),
            rta_hidden: BTreeSet::new(),
            rta_view: RtaView::default(),
            rta_split: None,
        }
    }
}

impl WinUi {
    /// Bring a floating window back inside the viewport.
    fn contained(mut self, viewport: (f64, f64)) -> WinUi {
        let (viewport_width, viewport_height) = viewport;
        let width = viewport_width.max(1.0);
        let height = viewport_height.max(1.0);

        self.width = self.width.clamp(MIN_FLOATING_WIDTH.min(width), width);
        self.height = self.height.clamp(MIN_FLOATING_HEIGHT.min(height), height);
        self.x = self.x.clamp(0.0, (width - self.width).max(0.0));
        self.y = self.y.clamp(0.0, (height - self.height).max(0.0));
        self
    }

    /// Centre a window on the viewport at the size it asks for.
    fn centered(mut self, hint: (f64, f64), viewport: (f64, f64)) -> WinUi {
        if !self.sized {
            self.width = hint.0.min(viewport.0 * FIRST_FLOAT_SHARE);
            self.height = hint.1.min(viewport.1 * FIRST_FLOAT_SHARE);
        }

        self.floating = true;

        let mut ui = self.contained(viewport);
        ui.x = ((viewport.0 - ui.width) / 2.0).max(0.0);
        ui.y = ((viewport.1 - ui.height) / 2.0).max(0.0);
        ui
    }

    fn resized(&self, edges: ResizeEdges, dx: f64, dy: f64, viewport: (f64, f64)) -> WinUi {
        let mut ui = self.clone();
        ui.sized = true;
        let (viewport_width, viewport_height) = viewport;

        if edges.left {
            let right = self.x + self.width;
            ui.x = (self.x + dx).clamp(0.0, (right - MIN_FLOATING_WIDTH).max(0.0));
            ui.width = right - ui.x;
        } else if edges.right {
            let available = (viewport_width - self.x).max(1.0);
            ui.width = (self.width + dx).clamp(MIN_FLOATING_WIDTH.min(available), available);
        }

        if edges.top {
            let bottom = self.y + self.height;
            ui.y = (self.y + dy).clamp(0.0, (bottom - MIN_FLOATING_HEIGHT).max(0.0));
            ui.height = bottom - ui.y;
        } else if edges.bottom {
            let available = (viewport_height - self.y).max(1.0);
            ui.height = (self.height + dy).clamp(MIN_FLOATING_HEIGHT.min(available), available);
        }

        ui
    }
}

/// One window of the workspace: what it shows, and everything about how it is
/// shown.
#[derive(Debug, Clone, PartialEq)]
struct Window {
    kind: WindowKind,
    ui: WinUi,
    open: bool,
}

impl Window {
    /// A new window showing `kind`, placed where that kind asks to be placed,
    /// and **closed**.
    fn new(kind: WindowKind) -> Self {
        Self {
            ui: kind.default_ui(),
            kind,
            open: false,
        }
    }

    /// The same, on the workspace.
    fn opened(kind: WindowKind) -> Self {
        Self {
            open: true,
            ..Self::new(kind)
        }
    }

    /// One window's row.
    fn encode(&self) -> Option<api::Value> {
        api::value_of(&StoredWindow::from_window(self))
    }
}

pub(crate) enum Msg {
    SetL10n(Phrases),
    Changed,
    ViewportResized,
    WorkspaceResized(f64),
    SetOpenWindows(OpenWindows),
    SetMixView(MixView),
    SetSurfaceView(SurfaceView),
    SetSettingsTab(SettingsTab),
    SelectSection(WindowKind, Option<Section>),
    SetToggled(api::WindowId, Rc<BTreeSet<GlobalId>>),
    SetRoutingKinds(api::WindowId, RoutingKinds),
    SetRoutingOpen(api::WindowId, Rc<BTreeSet<Opened>>),
    Retarget(WindowKind, WindowKind),
    Press(WindowKind, Press),
    ArmRemove(bool),
    RemoveTarget,
    Nothing,
    ToggleFloat(api::WindowId),
    RestoreLayout(api::WindowId),
    Focus(api::WindowId),
    ToggleMaximize(api::WindowId),
    SetRtaAttack(Attack),
    SetRtaRelease(Release),
    FilterRtaSource(SampleTarget),
    SetRtaView(RtaView),
    SetRtaSplit(Option<f64>),
    SetDspView(DspView),
    DragStart(api::WindowId, DragFrom, MouseEvent),
    DragMove(MouseEvent),
    DragEnd(bool),
    ResizeStart(api::WindowId, ResizeEdges, MouseEvent),
    ResizeMove(MouseEvent),
    ResizeEnd,
    DockResizeStart(DockSide, MouseEvent),
    ResetLayout,
    DockResizeMove(MouseEvent),
    DockResizeEnd,
    EvenDock(DockSide),
    StackResizeStart(DockSide, usize, MouseEvent),
    EvenStacks(DockSide, usize),
    StackResizeMove(MouseEvent),
    StackResizeEnd,
    ShowWindowMenu(api::WindowId, MouseEvent),
    WindowMenuKey(api::WindowId, KeyboardEvent),
    HideWindowMenu,
    RefitTabs,
    TabsScrolled(api::WindowId),
    CloseOthers(api::WindowId),
    /// Close the window standing at this id with every tab in it.
    CloseGroup(api::WindowId),
    Close(WindowKind),
    WebSocketError(ws::Error),
    SetPlayerTarget(api::TrackTarget),
    SetPlayerFeed(api::Insertion),
    PlayerControl(api::TakePlayerCommand),
    PlayerPoll,
    PlayerState(u64, u64, api::TakePlayerResponse),
    PlayerLoaded(u64, api::TakePlayerResponse),
    PlayerMoved(u64, api::TrackTarget, api::TakePlayerResponse),
    PlayerRestored(u64, api::TakePlayerResponse),
    PlayerControlled(u64, u64, api::TakePlayerResponse),
    PlayerRetry,
    PlayerPeaks(u64, Option<PeaksTail>),
    PlayerWave(player_waveform::WaveMsg),
    PlaylistLoad(PlayerItem),
    PlaylistAddLoaded,
    PlaylistRemove(PlayerItem),
    PlaylistDrag(Option<PlayerItem>),
    PlaylistDragOver(Option<PlayerItem>),
    PlaylistDropOn(PlayerItem),
    PlaylistStep(PlayerItem, isize),
    PlaylistPlayThrough(bool),
    PlaylistShown(bool),
    PlayerMenu(Option<PlayerMenu>),
}

impl From<ws::Error> for Msg {
    #[inline]
    fn from(err: ws::Error) -> Self {
        Msg::WebSocketError(err)
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) meters: MeterConfig,
    pub(crate) analyzer: AnalyzerConfig,
    pub(crate) graph: api::GraphConfig,
    pub(crate) solo: api::SoloConfig,
    pub(crate) server: api::ServerConfig,
    pub(crate) tracks: api::TracksConfig,
    pub(crate) theme: ThemeConfig,
    pub(crate) toolbar: ToolbarConfig,
    pub(crate) session: SessionId,
    pub(crate) ready: bool,
    #[prop_or_default]
    pub(crate) onwebsocketerror: Callback<ws::Error>,
}

/// The listener on the browser window's own resize.
struct ViewportListener {
    resize: Closure<dyn FnMut()>,
}

pub(crate) struct WindowManager {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    _dcas: Listener<Change<api::DcaId>>,
    _tracks: Listener<Change<api::TrackId>>,
    _sessions: Listener<()>,
    _plugins: Listener<Change<api::ChainHost>>,
    _config: Listener<Change<api::ConfigKey>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    errors: ErrorSink,
    _errors_handle: Option<ContextHandle<ErrorSink>>,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
    view: MixView,
    _view_handle: Option<ContextHandle<MixView>>,
    surfaces: SurfaceView,
    _surfaces_handle: Option<ContextHandle<SurfaceView>>,
    confirm_remove: bool,
    remove_anchor: NodeRef,
    viewport_listener: Option<ViewportListener>,
    windows: Windows,
    window_refs: RefCell<HashMap<api::WindowId, NodeRef>>,
    tab_refs: RefCell<HashMap<api::WindowId, NodeRef>>,
    /// Each row of tabs, by the window that is up in its box.
    strip_refs: RefCell<HashMap<api::WindowId, NodeRef>>,
    /// How far each row of tabs has given way; see [`tab_fit`].
    tab_rows: HashMap<api::WindowId, TabRow>,
    title_refs: RefCell<HashMap<api::WindowId, NodeRef>>,
    /// One persistent, lazily-created `.window-body` element per window,
    /// never rebuilt once made. A docked/floating/maximized shell embeds it
    /// with [`yew::virtual_dom::VNode::VRef`] rather than holding the body
    /// inline, so a transition moves this same element rather than replacing
    /// it: [`WindowManager::window_portals`] portals the window's real,
    /// stateful content into it once, and the element's *identity* -- not
    /// just its DOM position -- staying fixed is what a portal's event
    /// delegation needs. `create_portal` moves content to a new host
    /// correctly, but its event listeners stay bound to whichever host the
    /// portal was first attached to; a host that changes on every transition
    /// (a plain ref'd placeholder rebuilt with the shell) leaves clicks
    /// inside the moved content dead the moment the window ever transitions.
    body_hosts: RefCell<HashMap<api::WindowId, web_sys::Element>>,
    /// One persistent, lazily-created place per window inside the chrome's
    /// band of menus, for the window's page to portal its own menus into.
    /// Made and held exactly the way [`WindowManager::body_hosts`] is, and for
    /// exactly the same reason: a portal's event listeners stay bound to the
    /// host it first attached to, so a host rebuilt with the shell would leave
    /// a page's menus unpressable the moment the window ever docked, floated
    /// or maximized.
    ///
    /// This is the whole of how a page's menus reach the window's one band.
    /// The chrome cannot render into the page and must not be moved inside it,
    /// so it leaves the page a place out here instead -- the same bargain it
    /// already makes for the body, made a second time for a band.
    bar_hosts: RefCell<HashMap<api::WindowId, web_sys::Element>>,
    plugin_sections: RefCell<HashMap<WindowKind, Callback<Option<Section>>>>,
    window_toggled: RefCell<HashMap<api::WindowId, Callback<Rc<BTreeSet<GlobalId>>>>>,
    window_routing_open: RefCell<HashMap<api::WindowId, Callback<Rc<BTreeSet<Opened>>>>>,
    window_keys: RefCell<HashMap<WindowKind, AttrValue>>,
    on_rta_attack: Callback<Attack>,
    on_rta_release: Callback<Release>,
    on_rta_filter: Callback<SampleTarget>,
    on_rta_view: Callback<RtaView>,
    on_rta_split: Callback<Option<f64>>,
    on_dsp_view: Callback<DspView>,
    on_settings_tab: Callback<SettingsTab>,
    on_reset_layout: Callback<()>,
    row_ref: NodeRef,
    /// How wide the workspace row is, once it has been measured. What decides
    /// whether a side dock is drawn at all; see [`WindowManager::narrowed`].
    row_width: Option<f64>,
    row_size: SizeWatch,
    dock_widths: [f64; 2],
    layout_payload: Option<api::Value>,
    stored: RefCell<HashMap<api::WindowId, api::Value>>,
    dirty: RefCell<BTreeSet<api::WindowId>>,
    drag: Option<Drag>,
    drag_layout: Option<DragLayout>,
    /// Which window's menu is up, and the point it hangs from: where the
    /// right-click landed, or under the element the menu key was pressed on.
    window_menu: Option<(api::WindowId, (f64, f64))>,
    dock_target: Option<DockTarget>,
    rta_open: bool,
    rta_was_active: bool,
    resize: Option<Resize>,
    dock_resize: Option<DockResize>,
    stack_resize: Option<StackResize>,
    samples: GlobalSamples,
    _samples_handle: Option<ContextHandle<GlobalSamples>>,
    player: Option<PlayerOpen>,
    player_ticker: Option<Ticker>,
    /// Counts every player opened, so a late answer from one that already
    /// closed or was replaced can be told from the one in front of it.
    player_token: u64,
    /// What a restore last found nothing playing at, so a later change does
    /// not ask again and flash the empty player as loading. A session switch
    /// or a reconnect asks afresh.
    player_found_empty: Option<(PlayerItem, api::TrackTarget)>,
    /// Which press last asked the player to play a take, so that request is
    /// acted on once. Starts at whatever was asked before this manager
    /// existed, so mounting it again does not play that take a second time.
    player_asked: u64,
    /// The same for a press adding a take to the playlist.
    playlist_asked: u64,
    player_menu: Option<PlayerMenu>,
    player_file_anchor: NodeRef,
    player_output_anchor: NodeRef,
    /// The playlist row being dragged, and the row it is over.
    playlist_dragging: Option<PlayerItem>,
    playlist_landing: Option<PlayerItem>,
    /// A row moved from the keyboard, to be focused again once it is drawn
    /// in its new place: moving a node in the document drops its focus.
    playlist_refocus: Option<PlayerItem>,
}

impl WindowManager {
    /// Whether the RTA window should be present: true when anything with an
    /// analyzer toggle has it on, a port, a bus, or a single source feeding a
    /// bus.
    fn rta_active(&self) -> bool {
        let ports = self.global.ports().borrow();
        let buses = self.global.buses().borrow();

        ports.values().any(|p| p.analyze)
            || buses
                .values()
                .any(|b| b.analyze || b.inputs.values().any(|i| i.enabled && i.analyze))
    }

    /// The placement for a window, or one window's own defaults if there is no
    /// such window.
    fn ui(&self, id: api::WindowId) -> WinUi {
        self.windows
            .get(&id)
            .map(|window| window.ui.clone())
            .unwrap_or_default()
    }

    /// What one window shows.
    fn kind(&self, id: api::WindowId) -> Option<WindowKind> {
        self.windows.get(&id).map(|window| window.kind)
    }

    /// One window's placement, to be written to.
    fn ui_mut(&mut self, id: api::WindowId) -> Option<&mut WinUi> {
        let window = self.windows.get_mut(&id)?;
        self.dirty.borrow_mut().insert(id);
        Some(&mut window.ui)
    }

    /// What the window showing `kind` is aimed at, if there is one.
    fn aim_of<T>(&self, kind: WindowKind, get: impl FnOnce(&WinUi) -> Option<T>) -> Option<T> {
        get(&self.windows.get(&self.find(kind)?)?.ui)
    }

    /// Put a window's placement back, having worked on a copy of it, and carry
    /// *where it is* across to whatever shares its box.
    fn set_ui(&mut self, id: api::WindowId, ui: WinUi) {
        let Some(window) = self.windows.get_mut(&id) else {
            return;
        };

        window.ui = ui;
        self.dirty.borrow_mut().insert(id);

        let moved = self.ui(id);

        self.set_group_ui(id, |ui| {
            ui.floating = moved.floating;
            ui.dock = moved.dock;
            ui.maximized = moved.maximized;
            ui.x = moved.x;
            ui.y = moved.y;
            ui.width = moved.width;
            ui.height = moved.height;
            ui.sized = moved.sized;
            ui.share = moved.share;
        });
    }

    /// The window showing `kind`, if there is one.
    fn find(&self, kind: WindowKind) -> Option<api::WindowId> {
        self.windows
            .iter()
            .filter(|(_, window)| window.kind == kind)
            .map(|(&id, _)| id)
            .min()
    }

    /// The window showing `kind`, making one if there is none.
    fn find_or_create(&mut self, kind: WindowKind) -> api::WindowId {
        if let Some(id) = self.find(kind) {
            return id;
        }

        let slot = self.find_slot(kind);

        if let Some(id) = slot
            && let Some(window) = self.windows.get_mut(&id)
        {
            window.kind = kind;
            self.dirty.borrow_mut().insert(id);
            return id;
        }

        let id = new_window_id(&self.windows);
        self.windows.insert(id, Window::new(kind));
        id
    }

    /// The window that *is* the one for `kind`, whatever part of that thing it
    /// currently shows.
    fn find_slot(&self, kind: WindowKind) -> Option<api::WindowId> {
        self.windows
            .iter()
            .filter(|(_, window)| window.kind.same_window(kind))
            .map(|(&id, _)| id)
            .min()
    }

    fn window_ref(&self, id: api::WindowId) -> NodeRef {
        self.window_refs.borrow_mut().entry(id).or_default().clone()
    }

    fn tab_ref(&self, id: api::WindowId) -> NodeRef {
        self.tab_refs.borrow_mut().entry(id).or_default().clone()
    }

    fn strip_ref(&self, front: api::WindowId) -> NodeRef {
        self.strip_refs
            .borrow_mut()
            .entry(front)
            .or_default()
            .clone()
    }

    /// Look at every drawn row of tabs and let it give way a step if it
    /// overflows; see [`tab_fit`].
    fn fit_tabs(&mut self, ctx: &Context<Self>) {
        self.strip_refs
            .borrow_mut()
            .retain(|_, node| node.get().is_some());

        let strips = self.strip_refs.borrow();
        self.tab_rows.retain(|front, _| strips.contains_key(front));

        let mut redraw = false;

        for (front, node) in strips.iter() {
            let on_resize = ctx.link().callback(|_: f64| Msg::RefitTabs);
            let row = self.tab_rows.entry(*front).or_insert_with(TabRow::new);
            redraw |= row.look(node, on_resize);
        }

        if redraw {
            ctx.link().send_message(Msg::RefitTabs);
        }
    }

    /// One window's titlebar, which is what a drop offering to make a tab group
    /// is measured against.
    fn title_ref(&self, id: api::WindowId) -> NodeRef {
        self.title_refs.borrow_mut().entry(id).or_default().clone()
    }

    /// The one persistent `.window-body` element a window's content is
    /// always portaled into; see [`WindowManager::body_hosts`]. Made once,
    /// lazily, the first time a window needs it.
    fn body_host(&self, id: api::WindowId) -> web_sys::Element {
        self.body_hosts
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| {
                // A mounted WindowManager runs in a browser Document; the literal
                // "div" is a valid HTML tag, so create_element cannot reject its name.
                let element = web_sys::window()
                    .and_then(|window| window.document())
                    .expect("a document")
                    .create_element("div")
                    .expect("a div element");
                let flush = matches!(
                    self.windows.get(&id).map(|window| window.kind),
                    Some(WindowKind::Surface(_) | WindowKind::Tracks)
                );
                element.set_class_name(if flush {
                    "livemix-window-body livemix-flush"
                } else {
                    class::WINDOW_BODY
                });
                element
            })
            .clone()
    }

    /// The one persistent place inside this window's band of menus that its
    /// page portals its own menus into; see [`WindowManager::bar_hosts`]. It
    /// carries no box of its own -- the stylesheet gives it `display:
    /// contents` -- so a page's buttons stand as siblings of the window's own
    /// menu in the one band rather than as a box inside its gap.
    fn bar_host(&self, id: api::WindowId) -> web_sys::Element {
        self.bar_hosts
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| {
                // A mounted WindowManager runs in a browser Document; the literal
                // "div" is a valid HTML tag, so create_element cannot reject its name.
                let element = web_sys::window()
                    .and_then(|window| window.document())
                    .expect("a document")
                    .create_element("div")
                    .expect("a div element");
                element.set_class_name(class::WINDOW_BAR_MENUS);

                let host = element.clone();
                let watch = Closure::<dyn FnMut()>::new(move || sync_bar(&host));
                let init = web_sys::MutationObserverInit::new();
                init.set_child_list(true);

                if let Ok(observer) = web_sys::MutationObserver::new(watch.as_ref().unchecked_ref())
                {
                    let _ = observer.observe_with_options(&element, &init);
                }

                // Lives as long as the window's host, which is never dropped.
                watch.forget();
                element
            })
            .clone()
    }

    /// What a page is handed so its menus stand in the window's band. A page
    /// that is given this draws no band of its own.
    pub(super) fn page_menus(&self, id: api::WindowId) -> BarHost {
        BarHost::Band(self.bar_host(id))
    }

    /// What a window is drawn under, made once per window. See
    /// [`WindowManager::window_keys`].
    fn window_key(&self, kind: WindowKind) -> AttrValue {
        self.window_keys
            .borrow_mut()
            .entry(kind)
            .or_insert_with(|| kind.key())
            .clone()
    }

    /// One plugin editor's selected section, per window. Memoised so a render
    /// hands down the same callback it did last time.
    fn plugin_section(&self, ctx: &Context<Self>, kind: WindowKind) -> Callback<Option<Section>> {
        self.plugin_sections
            .borrow_mut()
            .entry(kind)
            .or_insert_with(|| {
                ctx.link()
                    .callback(move |section| Msg::SelectSection(kind, section))
            })
            .clone()
    }

    /// One inspecting window's "this is what I have open" callbacks, made once
    /// each. See [`Self::plugin_select`] for why they are not built per render.
    fn window_toggled(
        &self,
        ctx: &Context<Self>,
        id: api::WindowId,
    ) -> Callback<Rc<BTreeSet<GlobalId>>> {
        self.window_toggled
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| {
                ctx.link()
                    .callback(move |toggled| Msg::SetToggled(id, toggled))
            })
            .clone()
    }

    /// One routing window's "this is what I have opened out" callbacks, made
    /// once each, for the reason above.
    fn window_routing_open(
        &self,
        ctx: &Context<Self>,
        id: api::WindowId,
    ) -> Callback<Rc<BTreeSet<Opened>>> {
        self.window_routing_open
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| {
                ctx.link()
                    .callback(move |open| Msg::SetRoutingOpen(id, open))
            })
            .clone()
    }

    /// The share of the viewport a dock is drawn at, if it has one of its own.
    fn dock_width(&self, side: DockSide) -> Option<f64> {
        Some(self.dock_widths[side.width_index()?])
    }

    /// Every window currently represented by application state, in stable dock
    /// order. Floating windows retain that order for when they are docked
    /// again.
    fn present_windows(&self) -> Vec<(api::WindowId, Window)> {
        let mut present = self
            .windows
            .iter()
            .filter(|(_, window)| {
                if derived_presence(window.kind) {
                    return self.rta_open;
                }

                window.open
            })
            .map(|(&id, window)| (id, window.clone()))
            .collect::<Vec<_>>();

        sort_for_render(&mut present);
        present
    }

    /// The stacks one dock is holding, each as the windows taking turns in it in
    /// tab order, in the order they are drawn down the dock.
    fn docked_stacks(
        &self,
        side: DockSide,
        exclude: Option<api::WindowId>,
    ) -> Vec<Vec<api::WindowId>> {
        let mut stacks: Vec<(Group, Vec<api::WindowId>)> = Vec::new();

        for (id, Window { ui, .. }) in self.present_windows() {
            if ui.maximized || ui.floating || ui.dock != side || Some(id) == exclude {
                continue;
            }

            let group = Group::of(id, &ui);

            match stacks.iter_mut().find(|(other, _)| *other == group) {
                Some((_, stack)) => stack.push(id),
                None => stacks.push((group, vec![id])),
            }
        }

        stacks.into_iter().map(|(_, stack)| stack).collect()
    }

    /// How many of the two side docks have a window docked in them, whether or
    /// not they are being drawn.
    fn occupied_sides(&self) -> usize {
        [DockSide::Left, DockSide::Right]
            .into_iter()
            .filter(|side| !self.docked_stacks(*side, None).is_empty())
            .count()
    }

    /// **Whether the workspace is too narrow for its side docks**, as on a
    /// phone. The windows docked at the sides are then drawn maximized over
    /// the centre rather than squeezing it to nothing, and closing them shows
    /// the centre again. Only the drawing changes: they stay docked where they
    /// were, so a page widened again puts them back.
    ///
    /// Until the row is measured the viewport stands in for it, or a page
    /// opened narrow draws its side docks docked for a frame and then moves
    /// every one of them, remounting it, the moment the measurement lands.
    fn narrowed(&self) -> bool {
        let width = self.row_width.unwrap_or_else(|| viewport_size().0);
        too_narrow_for_docks(width, self.occupied_sides())
    }

    /// Whether this window is docked at a side and drawn maximized for it, per
    /// [`WindowManager::narrowed`].
    fn shown_narrowed(&self, ui: &WinUi) -> bool {
        !ui.floating && !ui.maximized && ui.dock.width_index().is_some() && self.narrowed()
    }

    /// Whether a side window drawn over the centre for a narrow workspace is
    /// put away, because a window in the centre was brought forward after it,
    /// as opening one from the window menu does.
    fn narrowed_behind(&self, ui: &WinUi) -> bool {
        self.shown_narrowed(ui)
            && self
                .docked_stacks(DockSide::Center, None)
                .iter()
                .flatten()
                .any(|id| self.ui(*id).z > ui.z)
    }

    /// The window showing in a stack, which is whichever of them was last
    /// brought forward.
    fn front_of(&self, stack: &[api::WindowId]) -> Option<api::WindowId> {
        stack
            .iter()
            .max_by_key(|id| (self.ui(**id).z, **id))
            .copied()
    }

    /// Every floating or maximized window, grouped into the boxes they share.
    /// The docked equivalent is [`WindowManager::docked_stacks`], one side at
    /// a time; this is the one grouping pass both `view()` and
    /// [`WindowManager::visible_front_windows`] need for the loose windows.
    fn loose_groups(&self) -> Vec<(Group, Vec<api::WindowId>)> {
        let mut loose: Vec<(Group, Vec<api::WindowId>)> = Vec::new();

        for (id, window) in self.present_windows() {
            if !(window.ui.maximized || window.ui.floating) {
                continue;
            }

            let group = Group::of(id, &window.ui);

            match loose.iter_mut().find(|(other, _)| *other == group) {
                Some((_, stack)) => stack.push(id),
                None => loose.push((group, vec![id])),
            }
        }

        loose
    }

    /// Every window whose content is actually shown right now: the front of
    /// each docked stack, plus the front of each floating or maximized group.
    /// This is exactly the set `view()` calls `render_window` for, kept in
    /// one place so [`WindowManager::window_portals`] never drifts from the
    /// shells it targets.
    fn visible_front_windows(&self) -> Vec<api::WindowId> {
        let mut ids = Vec::new();

        for side in DockSide::ALL {
            for stack in self.docked_stacks(side, None) {
                ids.extend(self.front_of(&stack));
            }
        }

        for (_, stack) in self.loose_groups() {
            ids.extend(self.front_of(&stack));
        }

        ids
    }

    /// The real, stateful body of every visible window, portaled into its
    /// [`WindowManager::body_host`]. Docked, floating and maximized shells
    /// are three structurally different places in the tree (nested inside a
    /// dock side column, or a flat sibling of it), so Yew's keyed diff cannot
    /// match a window across a move between them -- moving it is a real
    /// unmount, and every piece of local state in its body goes with it.
    /// Rendering the body here instead, in one list that never changes shape
    /// across that move, keeps it alive.
    fn window_portals(&self, ctx: &Context<Self>) -> Html {
        self.visible_front_windows()
            .into_iter()
            .filter_map(|id| {
                let window = self.windows.get(&id)?;
                let content = self.window_body(ctx, id, window);

                Some(create_portal(
                    html! { <div key={id.get()} style="display: contents;">{content}</div> },
                    self.body_host(id),
                ))
            })
            .collect::<Html>()
    }

    /// How a side dock is divided between the stacks it is holding.
    fn shares_in(&self, stacks: &[Vec<api::WindowId>]) -> Vec<f64> {
        let held = stacks
            .iter()
            .map(|stack| stack.first().and_then(|id| self.ui(*id).share))
            .collect::<Vec<_>>();

        stack_shares(&held)
    }

    /// The same division, with the region a drop is being previewed at standing
    /// in the column as the box it would become, at `at`.
    fn shares_around_drop(
        &self,
        stacks: &[Vec<api::WindowId>],
        at: Option<usize>,
    ) -> (Vec<f64>, Option<f64>) {
        let mut held = stacks
            .iter()
            .map(|stack| stack.first().and_then(|id| self.ui(*id).share))
            .collect::<Vec<_>>();

        let Some(at) = at.map(|at| at.min(held.len())) else {
            return (stack_shares(&held), None);
        };

        held.insert(at, None);

        let mut shares = stack_shares(&held);
        let region = shares.remove(at);
        (shares, Some(region))
    }

    /// Write one placement field to every window sharing a box.
    fn set_group_ui(&mut self, id: api::WindowId, apply: impl Fn(&mut WinUi)) {
        let group = Group::of(id, &self.ui(id));

        let members = self
            .windows
            .iter()
            .filter(|&(&other, window)| Group::of(other, &window.ui) == group)
            .map(|(&other, _)| other)
            .collect::<Vec<_>>();

        for member in members {
            if let Some(window) = self.windows.get_mut(&member) {
                apply(&mut window.ui);
                self.dirty.borrow_mut().insert(member);
            }
        }
    }

    /// Whether this dock is standing on screen because of the window being
    /// dragged out of it, rather than because of anything the drag can see.
    fn dock_reserved(&self, side: DockSide) -> bool {
        self.drag
            .is_some_and(|drag| drag.undock && self.ui(drag.id).dock == side)
    }

    /// What the point under the pointer is offering a dragged window, if
    /// anything.
    fn dock_target_at(&self, dragged: api::WindowId, x: f64, y: f64) -> Option<DockTarget> {
        let layout = self.drag_layout.as_ref()?;

        if let Some(target) = self.tab_target_at(layout, dragged, x, y) {
            return Some(target);
        }

        let rect = layout.row;

        let side = DockSide::HIT_ORDER.into_iter().find(|side| {
            let near = match side.width_index() {
                Some(_)
                    if self.docked_stacks(*side, Some(dragged)).is_empty()
                        && !self.dock_reserved(*side)
                        && !self.dock_offered(*side) =>
                {
                    EMPTY_DOCK_EDGE
                }
                Some(index) => (rect.width() * self.dock_widths[index] / 100.0)
                    .max(MIN_DOCK_WIDTH)
                    .max(DOCK_EDGE),
                None => DOCK_EDGE,
            };

            side.contains_pointer(&rect, x, y, near, DOCK_EDGE)
        })?;

        let stacks = self.docked_stacks(side, Some(dragged));

        let midpoints = stacks
            .iter()
            .filter_map(|stack| {
                let front = self.front_of(stack)?;
                layout
                    .boxes
                    .get(&Group::of(front, &self.ui(front)))
                    .copied()
            })
            .collect::<Vec<_>>();

        let index = dock_insertion_index(y, &midpoints);

        if self.stays_put(dragged, side, index) {
            return Some(DockTarget::Stay);
        }

        Some(DockTarget::Stack { side, index })
    }

    /// Close one window, whatever closing it means for its kind.
    fn close_window(&mut self, id: WindowKind) {
        match id {
            WindowKind::Rta => {
                self.rta_open = false;
                self.close_rta();
            }
            WindowKind::Player => {
                self.close_player();
                self.open_windows.close(id);
            }
            WindowKind::Mix(view) if self.view.feeding(view).is_some() => {
                self.open_windows.close(id);
                self.view.remove_view(view);

                if let Some(window) = self.find(id) {
                    self.forget(window);
                }
            }
            id => self.open_windows.close(id),
        }
    }

    /// Measure the workspace a drag is about to be aimed around; see
    /// [`DragLayout`].
    fn measure_for_drag(&self) -> Option<DragLayout> {
        let mut layout = DragLayout {
            row: DragRect::of(&self.row_ref)?,
            hit: HashMap::new(),
            boxes: HashMap::new(),
            tabs: HashMap::new(),
        };

        for (id, window) in self.present_windows() {
            let group = Group::of(id, &window.ui);

            if let Some(rect) = DragRect::of(&self.tab_ref(id)) {
                layout.tabs.insert(id, rect.mid_x());
            }

            if let Some(rect) = DragRect::of(&self.title_ref(id)) {
                layout.hit.insert(group, rect);
            }

            if let Some(rect) = DragRect::of(&self.window_ref(id)) {
                layout.boxes.insert(group, rect.mid_y());
            }
        }

        Some(layout)
    }

    /// Whether this dock is the one a drag is currently being offered, which is
    /// what widens an empty one's band once its preview is standing in the row.
    fn dock_offered(&self, side: DockSide) -> bool {
        matches!(self.dock_target, Some(DockTarget::Stack { side: offered, .. }) if offered == side)
    }

    /// Whether standing `dragged` up at `index` in `side` would put it back
    /// exactly where it already is.
    fn stays_put(&self, dragged: api::WindowId, side: DockSide, index: usize) -> bool {
        let ui = self.ui(dragged);

        if ui.floating || ui.maximized || ui.region.is_some() || ui.dock != side {
            return false;
        }

        self.docked_stacks(side, None)
            .iter()
            .position(|stack| stack.contains(&dragged))
            == Some(index)
    }

    /// The box whose titlebar or tab strip is under the pointer, and where along
    /// its tabs a drop would land.
    fn tab_target_at(
        &self,
        layout: &DragLayout,
        dragged: api::WindowId,
        x: f64,
        y: f64,
    ) -> Option<DockTarget> {
        let dragged_group = Group::of(dragged, &self.ui(dragged));

        let reorder = self
            .drag
            .is_some_and(|drag| drag.id == dragged && drag.from == DragFrom::Tab);

        for (id, window) in self.present_windows() {
            let group = Group::of(id, &window.ui);

            if group == dragged_group && !reorder {
                continue;
            }

            let Some(hit) = layout.hit.get(&group) else {
                continue;
            };

            if !hit.contains(x, y) {
                continue;
            }

            let mut stack = self.group_members(group);
            stack.retain(|id| *id != dragged);

            if stack.is_empty() {
                continue;
            }

            let midpoints = stack
                .iter()
                .filter_map(|id| layout.tabs.get(id).copied())
                .collect::<Vec<_>>();

            let index = if midpoints.is_empty() {
                stack.len()
            } else {
                dock_insertion_index(x, &midpoints)
            };

            return Some(DockTarget::Tab { group, index });
        }

        None
    }

    /// Put one window into a box that is already on screen, as a tab at `index`.
    fn join_group(&mut self, id: api::WindowId, group: Group, index: usize) {
        let Some(&host) = self
            .group_members(group)
            .iter()
            .find(|&&member| member != id)
        else {
            return;
        };

        let region = group.region(&self.windows);
        let placement = self.ui(host);

        self.set_group_ui(host, |ui| ui.region = Some(region));

        if let Some(window) = self.windows.get_mut(&id) {
            window.ui.region = Some(region);
            window.ui.floating = placement.floating;
            window.ui.dock = placement.dock;
            window.ui.maximized = placement.maximized;
            window.ui.x = placement.x;
            window.ui.y = placement.y;
            window.ui.width = placement.width;
            window.ui.height = placement.height;
            window.ui.sized = placement.sized;
            window.ui.share = placement.share;
            self.dirty.borrow_mut().insert(id);
        }

        if placement.floating {
            let mut members = self.group_members(group);
            members.retain(|member| *member != id);
            members.insert(index.min(members.len()), id);

            for (dock_order, member) in members.into_iter().enumerate() {
                if let Some(window) = self.windows.get_mut(&member) {
                    window.ui.dock_order = dock_order as u32;
                    self.dirty.borrow_mut().insert(member);
                }
            }

            return;
        }

        let side = placement.dock;
        let stacks = self.docked_stacks(side, None);

        let stack = stacks
            .iter()
            .position(|stack| stack.contains(&host))
            .unwrap_or(stacks.len());

        order_in_stack(&mut self.windows, side, stacks, id, stack, index);
        self.dirty
            .borrow_mut()
            .extend(docked_ids(&self.windows, side));
    }

    /// Every present window sharing one box, in the order its tabs are drawn.
    fn group_members(&self, group: Group) -> Vec<api::WindowId> {
        self.present_windows()
            .into_iter()
            .filter(|(id, window)| Group::of(*id, &window.ui) == group)
            .map(|(id, _)| id)
            .collect()
    }

    /// The size a window asks for when it is popped out.
    fn float_size_hint(&self, id: api::WindowId) -> (f64, f64) {
        let default = self
            .kind(id)
            .map(|kind| kind.default_ui())
            .unwrap_or_default();

        let Some(el) = self.window_ref(id).cast::<HtmlElement>() else {
            return (default.width, default.height);
        };

        let rect = el.get_bounding_client_rect();

        (
            default.width.max(rect.width()),
            default.height.max(rect.height()),
        )
    }

    /// Pop a window out into the middle of the screen at the size it asks for.
    fn float_geometry(&self, id: api::WindowId, ui: WinUi) -> WinUi {
        ui.centered(self.float_size_hint(id), viewport_size())
    }

    /// Take a window out of the box it was in and leave it floating where the
    /// drag let go of it.
    fn float_at(&mut self, drag: Drag, carried: &[api::WindowId]) {
        if let Some(window) = self.windows.get_mut(&drag.id) {
            if carried.len() == 1 {
                window.ui.region = None;
            }

            window.ui.share = None;
            window.ui.maximized = false;
            self.dirty.borrow_mut().insert(drag.id);
        }

        let mut ui = self.float_geometry(drag.id, self.ui(drag.id));

        let (viewport_width, viewport_height) = viewport_size();
        ui.x = (drag.x - drag.dx).clamp(0.0, (viewport_width - ui.width).max(0.0));
        ui.y = (drag.y - drag.dy).clamp(0.0, (viewport_height - ui.height).max(0.0));
        self.set_ui(drag.id, ui);
    }

    /// Bring every floating window back inside the viewport, reporting whether
    /// anything had to move.
    fn contain_floating(&mut self) -> bool {
        let viewport = viewport_size();
        let mut moved = false;

        for (&id, window) in self.windows.iter_mut() {
            if !window.ui.floating {
                continue;
            }

            let contained = window.ui.clone().contained(viewport);

            if contained != window.ui {
                window.ui = contained;
                moved = true;
                self.dirty.borrow_mut().insert(id);
            }
        }

        moved
    }

    /// Where a window lands the first time it is opened.
    fn dock_for(&self, kind: WindowKind) -> DockSide {
        kind.default_dock()
    }

    /// Put a window where one nobody has arranged arrives: floating on its own
    /// for a kind that opens that way, into the box filling the workspace if
    /// one is maximized, and otherwise into its dock.
    fn place_unarranged(&mut self, id: api::WindowId, kind: WindowKind) {
        if kind.opens_floating() {
            self.float_alone(id, kind);
            return;
        }

        match self.maximized_group(id) {
            Some(group) => {
                let index = self.group_members(group).len();
                self.join_group(id, group, index);
            }
            None => {
                let side = self.dock_for(kind);
                self.place_in_dock(id, side);
            }
        }
    }

    /// Float a window on its own in the middle of the workspace, out of any
    /// box it was part of, at the size its kind asks for unless one was set by
    /// hand.
    fn float_alone(&mut self, id: api::WindowId, kind: WindowKind) {
        let Some(window) = self.windows.get_mut(&id) else {
            return;
        };

        let default = kind.default_ui();

        window.ui.region = None;
        window.ui.share = None;
        window.ui.maximized = false;

        let ui = window
            .ui
            .clone()
            .centered((default.width, default.height), viewport_size());

        self.set_ui(id, ui);
    }

    /// Put a window into a dock the way one nobody has arranged arrives there.
    fn maximized_group(&self, exclude: api::WindowId) -> Option<Group> {
        self.present_windows()
            .into_iter()
            .find(|(id, window)| *id != exclude && window.ui.maximized)
            .map(|(id, window)| Group::of(id, &window.ui))
    }

    fn place_in_dock(&mut self, id: api::WindowId, side: DockSide) {
        match self
            .docked_stacks(side, Some(id))
            .first()
            .and_then(|stack| stack.first())
            .copied()
        {
            Some(host) => {
                let group = Group::of(host, &self.ui(host));
                let index = self.group_members(group).len();
                self.join_group(id, group, index);
            }
            None => {
                let stacks = self.docked_stacks(side, Some(id));
                dock_window_at(&mut self.windows, side, stacks, &[id], 0);
                self.dirty
                    .borrow_mut()
                    .extend(docked_ids(&self.windows, side));
            }
        }
    }

    /// Put a window at the front, marking every row the renumbering moved.
    fn raise(&mut self, id: api::WindowId) -> bool {
        if !bring_to_front(&mut self.windows, id) {
            return false;
        }

        self.dirty_all();
        true
    }

    /// The buttons a particular window puts in its own titlebar, before the
    /// dock/minimize/close set every window has.
    fn config_aim(&self) -> Option<ConfigTarget> {
        let target = self.aim_of(WindowKind::Config, |ui| ui.config_target)?;
        self.config_exists(target).then_some(target)
    }

    /// Whether what the edit window is aimed at is still in the model.
    fn config_exists(&self, target: ConfigTarget) -> bool {
        match target {
            ConfigTarget::Port(id) => self.global.ports().borrow().get(&id).is_some(),
            ConfigTarget::Bus(id) => self.global.buses().borrow().get(&id).is_some(),
            ConfigTarget::Dca(id) => self.global.dcas().borrow().get(&id).is_some(),
            ConfigTarget::Controller(id) => controllers::held(&self.global, id).is_some(),
            ConfigTarget::Node(id) => nodes::held(&self.global, id).is_some(),
            ConfigTarget::Track(id) => self.global.tracks().borrow().get(&id).is_some(),
            ConfigTarget::BusInput(bus, port) => self
                .global
                .buses()
                .borrow()
                .get(&bus)
                .is_some_and(|bus| bus.inputs.contains_key(&port)),
        }
    }

    /// The session the session window is naming, if it is still one there is.
    fn session_aim(&self) -> Option<SessionId> {
        let session_id = self.aim_of(WindowKind::Session, |ui| ui.session_target)?;

        self.global
            .sessions()
            .borrow()
            .contains_key(&session_id)
            .then_some(session_id)
    }

    /// Put the analyzer on screen, having just been told something is being
    /// analyzed.
    fn open_analyzer(&mut self) {
        let id = self.find_or_create(WindowKind::Rta);
        self.dirty.borrow_mut().insert(id);

        if !self.ui(id).arranged {
            match self.maximized_group(id) {
                Some(group) => {
                    let index = self.group_members(group).len();
                    self.join_group(id, group, index);
                }
                None => {
                    let side = self.dock_for(WindowKind::Rta);
                    self.place_in_dock(id, side);
                }
            }
        }

        self.raise(id);

        self.persist_dirty();
    }

    /// Disable analysis on every currently-analyzed target.
    fn close_rta(&mut self) {
        let mut port_ids = Vec::new();
        let mut bus_ids = Vec::new();
        let mut bus_input_ids = Vec::new();

        {
            let ports = self.global.ports().borrow();
            let buses = self.global.buses().borrow();

            port_ids.extend(ports.values().filter(|p| p.analyze).map(|p| p.id));

            for bus in buses.values() {
                if bus.analyze {
                    bus_ids.push(bus.id);
                }

                bus_input_ids.extend(
                    bus.inputs
                        .iter()
                        .filter(|(_, i)| i.enabled && i.analyze)
                        .map(|(&port, _)| (bus.id, port)),
                );
            }
        }

        for port_id in port_ids {
            self.global.set_port_analyze(port_id, false);
        }

        for bus_id in bus_ids {
            self.global.set_bus_analyze(bus_id, false);
        }

        for (bus_id, from_port) in bus_input_ids {
            self.global.set_bus_input_analyze(bus_id, from_port, false);
        }
    }
}

impl Component for WindowManager {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let link = ctx.link();
        let _ports = global.on_ports(link.callback(|_| Msg::Changed));
        let _buses = global.on_buses(link.callback(|_| Msg::Changed));
        let _dcas = global.on_dcas(link.callback(|_| Msg::Changed));
        let _tracks = global.on_tracks(link.callback(|_| Msg::Changed));
        let _sessions = global.on_sessions(link.callback(|()| Msg::Changed));
        let _plugins = global.on_plugins(link.callback(|_| Msg::Changed));
        let _config = global.on_config(
            link.batch_callback(|change| shapes_workspace(&change).then_some(Msg::Changed)),
        );

        let (l10n, _l10n_handle) =
            link_ctx::<Self, Phrases>(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let (errors, _errors_handle) = link_ctx::<Self, ErrorSink>(ctx.link(), Callback::noop());

        let (open_windows, _open_windows_handle) =
            link_ctx::<Self, OpenWindows>(ctx.link(), ctx.link().callback(Msg::SetOpenWindows));

        let player_asked = open_windows.player_of().map_or(0, |(_, asked)| asked);
        let playlist_asked = open_windows.playlist_add_of().map_or(0, |(_, asked)| asked);

        let (view, _view_handle) =
            link_ctx::<Self, MixView>(ctx.link(), ctx.link().callback(Msg::SetMixView));

        let (surfaces, _surfaces_handle) =
            link_ctx::<Self, SurfaceView>(ctx.link(), ctx.link().callback(Msg::SetSurfaceView));

        let (samples, _samples_handle) =
            link_ctx::<Self, GlobalSamples>(ctx.link(), Callback::noop());

        let default = DecodedLayout::shipped(global.server().borrow().satellite);

        let mut manager = Self {
            global,
            _global_handle,
            _ports,
            _buses,
            _dcas,
            _tracks,
            _sessions,
            _plugins,
            _config,
            l10n,
            _l10n_handle,
            errors,
            _errors_handle,
            open_windows,
            _open_windows_handle,
            view,
            _view_handle,
            surfaces,
            _surfaces_handle,
            samples,
            _samples_handle,
            confirm_remove: false,
            remove_anchor: NodeRef::default(),
            viewport_listener: None,
            windows: default.windows,
            window_refs: RefCell::new(HashMap::new()),
            tab_refs: RefCell::new(HashMap::new()),
            strip_refs: RefCell::new(HashMap::new()),
            tab_rows: HashMap::new(),
            title_refs: RefCell::new(HashMap::new()),
            body_hosts: RefCell::new(HashMap::new()),
            bar_hosts: RefCell::new(HashMap::new()),
            plugin_sections: RefCell::new(HashMap::new()),
            window_toggled: RefCell::new(HashMap::new()),
            window_routing_open: RefCell::new(HashMap::new()),
            window_keys: RefCell::new(HashMap::new()),
            on_rta_attack: link.callback(Msg::SetRtaAttack),
            on_rta_release: link.callback(Msg::SetRtaRelease),
            on_rta_filter: link.callback(Msg::FilterRtaSource),
            on_rta_view: link.callback(Msg::SetRtaView),
            on_rta_split: link.callback(Msg::SetRtaSplit),
            on_dsp_view: link.callback(Msg::SetDspView),
            on_settings_tab: link.callback(Msg::SetSettingsTab),
            on_reset_layout: link.callback(|()| Msg::ResetLayout),
            row_ref: NodeRef::default(),
            row_width: None,
            row_size: SizeWatch::new(),
            dock_widths: default.dock_widths,
            layout_payload: None,
            stored: RefCell::new(HashMap::new()),
            dirty: RefCell::new(BTreeSet::new()),
            drag: None,
            drag_layout: None,
            window_menu: None,
            dock_target: None,
            rta_open: false,
            rta_was_active: false,
            resize: None,
            dock_resize: None,
            stack_resize: None,
            player: None,
            player_ticker: None,
            player_token: 0,
            player_found_empty: None,
            player_asked,
            playlist_asked,
            player_menu: None,
            player_file_anchor: NodeRef::default(),
            player_output_anchor: NodeRef::default(),
            playlist_dragging: None,
            playlist_landing: None,
            playlist_refocus: None,
        };
        manager.load_layout();
        manager.restore_player(ctx);

        // The toolbar mounts long before `ready` does, so a press can reach
        // `OpenWindows` before this component exists to react to it: that
        // press is sitting in the context value `link_ctx` just captured
        // above, as ordinary starting state, rather than arriving as its own
        // `Msg::SetOpenWindows` the way every later press does. Nothing else
        // ever turns `asked_for` into a raise, so without this a window
        // pressed during that gap opens wherever the restored layout put it
        // and silently never comes to the front. Bring it forward once, here,
        // so a deliberate activation always beats whatever the layout restore
        // put in front of it.
        if let Some(kind) = manager.open_windows.asked_for() {
            let id = manager.find_or_create(kind);

            if let Some(window) = manager.windows.get_mut(&id) {
                window.open = true;
            }

            manager.dirty.borrow_mut().insert(id);

            if !manager.ui(id).arranged {
                manager.place_unarranged(id, kind);
            }

            manager.raise(id);
            manager.persist_dirty();
        }

        manager.publish_open();
        manager
    }

    fn rendered(&mut self, ctx: &Context<Self>, first_render: bool) {
        for host in self.bar_hosts.borrow().values() {
            sync_bar(host);
        }

        self.fit_tabs(ctx);
        self.refocus_playlist_row();
        self.settle_player_scroll();

        self.row_size
            .measure(&self.row_ref, ctx.link().callback(Msg::WorkspaceResized));

        if !first_render {
            return;
        }

        let Some(window) = web_sys::window() else {
            return;
        };

        let link = ctx.link().clone();
        let resize = Closure::<dyn FnMut()>::new(move || {
            link.send_message(Msg::ViewportResized);
        });

        _ = window.add_event_listener_with_callback("resize", resize.as_ref().unchecked_ref());
        self.viewport_listener = Some(ViewportListener { resize });
    }

    fn destroy(&mut self, _: &Context<Self>) {
        self.row_size.disconnect();

        let (Some(listener), Some(window)) = (self.viewport_listener.take(), web_sys::window())
        else {
            return;
        };

        _ = window.remove_event_listener_with_callback(
            "resize",
            listener.resize.as_ref().unchecked_ref(),
        );
    }

    /// The two moments the surface is put back rather than merely kept up to
    /// date. Told to this component rather than inferred from a missing layout,
    /// which also happens while a write is in flight.
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if !ctx.props().ready {
            self.layout_payload = None;
            return true;
        }

        if ctx.props().session != old.session || !old.ready {
            self.apply_layout(self.shipped());
            self.layout_payload = None;
            self.player_found_empty = None;

            self.dirty.borrow_mut().clear();
            self.stored.borrow_mut().clear();
        }

        self.load_layout();
        self.restore_player(ctx);
        true
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::ViewportResized => {
                let mut changed = self.contain_floating();

                let viewport_width = viewport_size().0;

                if too_narrow_for_docks(viewport_width, self.occupied_sides()) {
                    return changed;
                }

                for side in DockSide::ALL {
                    let Some(index) = side.width_index() else {
                        continue;
                    };

                    let held = resized_dock(side, self.dock_widths[index], 0.0, viewport_width);

                    if held != self.dock_widths[index] {
                        self.dock_widths[index] = held;
                        changed = true;
                    }
                }

                changed
            }
            Msg::WorkspaceResized(width) => {
                let before = self.narrowed();
                self.row_width = Some(width);
                self.narrowed() != before
            }
            Msg::Changed => {
                let active = self.rta_active();

                if active && !self.rta_was_active {
                    self.rta_open = true;
                    self.open_analyzer();
                }

                self.rta_was_active = active;

                // The channel an open player was attached to just went away
                // -- there is nothing left for it to play into, so the
                // window closes the same way opening it would have simply
                // left Play off the take's menu had the channel already been
                // gone.
                let player_target_gone = self
                    .player
                    .as_ref()
                    .is_some_and(|player| !player::target_exists(&self.global, player.target()));

                if player_target_gone {
                    self.close_window(WindowKind::Player);
                }

                self.load_layout();
                self.restore_player(ctx);

                self.prune();
                true
            }
            Msg::SetOpenWindows(open_windows) => {
                let should_persist =
                    self.open_windows.persistence_revision() != open_windows.persistence_revision();
                let opened = open_windows
                    .open_windows()
                    .difference(self.open_windows.open_windows())
                    .copied()
                    .collect::<Vec<_>>();

                let closed = self
                    .open_windows
                    .open_windows()
                    .difference(open_windows.open_windows())
                    .copied()
                    .collect::<Vec<_>>();

                self.open_windows = open_windows;

                if let Some((from, to)) = self.open_windows.retargeted()
                    && let Some(id) = self.find(from)
                    && let Some(window) = self.windows.get_mut(&id)
                {
                    window.kind = to;
                    self.dirty.borrow_mut().insert(id);
                }

                if should_persist
                    && let Some(WindowKind::Routing(filter)) = self.open_windows.asked_for()
                    && let Some(seed) = filter.seed
                {
                    let id = self.find_or_create(WindowKind::Routing(filter));

                    if let Some(ui) = self.ui_mut(id)
                        && ui.routing_kinds != seed
                    {
                        ui.routing_kinds = seed;
                        self.dirty.borrow_mut().insert(id);
                    }
                }

                if should_persist {
                    for kind in closed {
                        if let Some(id) = self.find(kind)
                            && let Some(window) = self.windows.get_mut(&id)
                            && window.open
                        {
                            window.open = false;
                            self.dirty.borrow_mut().insert(id);
                        }
                    }
                }

                if let Some(target) = self.open_windows.config_of() {
                    let id = self.find_or_create(WindowKind::Config);

                    if let Some(ui) = self.ui_mut(id)
                        && ui.config_target != Some(target)
                    {
                        ui.config_target = Some(target);
                    }
                }

                if let Some(session_id) = self.open_windows.session_of() {
                    let id = self.find_or_create(WindowKind::Session);

                    if let Some(ui) = self.ui_mut(id)
                        && ui.session_target != Some(session_id)
                    {
                        ui.session_target = Some(session_id);
                    }
                }

                if let Some(device) = self.open_windows.device_of() {
                    let id = self.find_or_create(WindowKind::Settings);

                    if let Some(ui) = self.ui_mut(id) {
                        if ui.settings_device.as_deref() != Some(&*device) {
                            ui.settings_device = Some(device);
                        }

                        ui.settings_tab = SettingsTab::Audio;
                    }
                }

                if let Some((item, asked)) = self.open_windows.player_of()
                    && asked != self.player_asked
                {
                    self.player_asked = asked;
                    self.find_or_create(WindowKind::Player);

                    if let Some(target) = self.effective_player_target(item) {
                        self.open_player(ctx, item, target);
                    }
                }

                if let Some((item, asked)) = self.open_windows.playlist_add_of()
                    && asked != self.playlist_asked
                {
                    self.playlist_asked = asked;
                    self.add_to_playlist(item);
                }

                if should_persist {
                    for kind in opened {
                        let id = self.find_or_create(kind);

                        if let Some(window) = self.windows.get_mut(&id) {
                            window.open = true;
                        }

                        self.dirty.borrow_mut().insert(id);

                        if !self.ui(id).arranged {
                            self.place_unarranged(id, kind);
                        }
                    }

                    if let Some(kind) = self.open_windows.asked_for()
                        && let Some(id) = self.find(kind)
                    {
                        self.raise(id);
                    }

                    self.persist_dirty();
                }

                true
            }
            Msg::SetMixView(view) => {
                self.view = view;
                true
            }
            Msg::SetSurfaceView(surfaces) => {
                self.surfaces = surfaces;
                true
            }
            Msg::SetSettingsTab(tab) => {
                let id = self.find_or_create(WindowKind::Settings);
                let Some(ui) = self.ui_mut(id) else {
                    return false;
                };

                if ui.settings_tab == tab {
                    return false;
                }

                ui.settings_tab = tab;
                self.persist_dirty();
                true
            }
            Msg::Nothing => false,
            Msg::Press(id, press) => {
                self.open_windows.press(id, press);
                false
            }
            Msg::ArmRemove(armed) => {
                self.confirm_remove = armed;
                true
            }
            Msg::RemoveTarget => {
                self.confirm_remove = false;

                let taken = self
                    .find(WindowKind::Config)
                    .and_then(|id| self.ui_mut(id))
                    .and_then(|ui| ui.config_target.take());

                if let Some(target) = taken {
                    match target {
                        ConfigTarget::Port(port_id) => {
                            let direction = self
                                .global
                                .ports()
                                .borrow()
                                .get(&port_id)
                                .map(|port| port.direction);

                            if let Some(direction) = direction {
                                self.global.remove_port(direction, port_id);
                            }
                        }
                        ConfigTarget::Bus(bus_id) => self.global.remove_bus(bus_id),
                        ConfigTarget::Dca(dca_id) => self.global.remove_dca(dca_id),
                        ConfigTarget::Controller(id) => {
                            controllers::remove(&self.global, id);
                        }
                        ConfigTarget::Track(id) => self.global.remove_track(id),
                        ConfigTarget::BusInput(..) | ConfigTarget::Node(..) => {}
                    }

                    self.open_windows.close(WindowKind::Config);
                }

                self.persist_dirty();
                true
            }
            Msg::Retarget(from, to) => {
                self.open_windows.retarget(from, to);
                false
            }
            Msg::SelectSection(kind, section) => {
                let window = self.find_or_create(kind);
                let Some(ui) = self.ui_mut(window) else {
                    return false;
                };

                if ui.section == section {
                    return false;
                }

                ui.section = section;
                self.persist_dirty();
                true
            }
            Msg::SetToggled(id, toggled) => {
                let Some(ui) = self.ui_mut(id) else {
                    return false;
                };

                if ui.toggled == *toggled {
                    return false;
                }

                ui.toggled = (*toggled).clone();
                self.persist_dirty();
                true
            }
            Msg::SetRoutingKinds(id, kinds) => {
                let Some(ui) = self.ui_mut(id) else {
                    return false;
                };

                if ui.routing_kinds == kinds {
                    return false;
                }

                ui.routing_kinds = kinds;
                self.persist_dirty();
                true
            }
            Msg::SetRoutingOpen(id, open) => {
                let Some(ui) = self.ui_mut(id) else {
                    return false;
                };

                if ui.routing_open == *open {
                    return false;
                }

                ui.routing_open = (*open).clone();
                self.persist_dirty();
                true
            }
            Msg::ToggleFloat(id) => {
                let ui = self.ui(id);

                if !ui.floating {
                    let ui = self.float_geometry(id, ui);
                    self.set_ui(id, ui);
                } else {
                    let stacks = self.docked_stacks(ui.dock, Some(id));
                    let index = stacks.len();
                    dock_window_at(&mut self.windows, ui.dock, stacks, &[id], index);
                    self.dirty
                        .borrow_mut()
                        .extend(docked_ids(&self.windows, ui.dock));
                }

                self.mark_arranged(id, true);
                self.raise(id);
                self.persist_dirty();
                true
            }
            Msg::RestoreLayout(id) => {
                let Some(kind) = self.kind(id) else {
                    return false;
                };

                let default = kind.default_ui();

                if let Some(window) = self.windows.get_mut(&id) {
                    window.ui.region = None;
                    window.ui.share = None;
                    window.ui.maximized = false;
                    window.ui.sized = false;
                    window.ui.x = default.x;
                    window.ui.y = default.y;
                    window.ui.width = default.width;
                    window.ui.height = default.height;
                    self.dirty.borrow_mut().insert(id);
                }

                if kind.opens_floating() {
                    self.float_alone(id, kind);
                } else {
                    let side = self.dock_for(kind);
                    self.place_in_dock(id, side);
                }

                self.mark_arranged(id, false);
                self.raise(id);
                self.persist_dirty();
                true
            }
            Msg::Focus(id) => {
                let changed = self.raise(id);

                if changed {
                    self.persist_dirty();
                }

                changed
            }
            Msg::ToggleMaximize(id) => {
                let mut ui = self.ui(id);
                ui.maximized = !ui.maximized;
                self.set_ui(id, ui);
                self.raise(id);
                self.persist_dirty();
                true
            }
            Msg::SetRtaAttack(attack) => {
                let id = self.find_or_create(WindowKind::Rta);
                let Some(ui) = self.ui_mut(id) else {
                    return false;
                };

                if ui.rta_attack == attack {
                    return false;
                }

                ui.rta_attack = attack;
                self.persist_dirty();
                true
            }
            Msg::SetRtaRelease(release) => {
                let id = self.find_or_create(WindowKind::Rta);
                let Some(ui) = self.ui_mut(id) else {
                    return false;
                };

                if ui.rta_release == release {
                    return false;
                }

                ui.rta_release = release;
                self.persist_dirty();
                true
            }
            Msg::FilterRtaSource(target) => {
                let id = self.find_or_create(WindowKind::Rta);
                let Some(ui) = self.ui_mut(id) else {
                    return false;
                };

                if !ui.rta_hidden.remove(&target) {
                    ui.rta_hidden.insert(target);
                }

                self.persist_dirty();
                true
            }
            Msg::SetRtaView(view) => {
                let id = self.find_or_create(WindowKind::Rta);
                let Some(ui) = self.ui_mut(id) else {
                    return false;
                };

                if ui.rta_view == view {
                    return false;
                }

                ui.rta_view = view;
                self.persist_dirty();
                true
            }
            Msg::SetRtaSplit(split) => {
                let id = self.find_or_create(WindowKind::Rta);
                let Some(ui) = self.ui_mut(id) else {
                    return false;
                };

                if ui.rta_split == split {
                    return false;
                }

                ui.rta_split = split;
                self.persist_dirty();
                true
            }
            Msg::SetDspView(view) => {
                let id = self.find_or_create(WindowKind::Dsp);
                let Some(ui) = self.ui_mut(id) else {
                    return false;
                };

                if ui.dsp_view == view {
                    return false;
                }

                ui.dsp_view = view;
                self.persist_dirty();
                true
            }
            Msg::DragStart(id, from, e) => {
                self.remember_docked_geometry(id);
                let ui = self.ui(id);

                e.prevent_default();
                self.resize = None;
                self.dock_resize = None;
                self.stack_resize = None;
                self.dock_target = None;

                if self.raise(id) {
                    self.persist_dirty();
                }

                let held = match from {
                    DragFrom::Tab => Some(self.tab_ref(id)),
                    DragFrom::Titlebar if !ui.floating => Some(self.window_ref(id)),
                    DragFrom::Titlebar => None,
                };

                let (origin_x, origin_y) = held
                    .and_then(|held| held.cast::<HtmlElement>())
                    .map(|el| {
                        let rect = el.get_bounding_client_rect();
                        (rect.left(), rect.top())
                    })
                    .unwrap_or((ui.x, ui.y));

                self.drag_layout = self.measure_for_drag();

                self.drag = Some(Drag {
                    id,
                    from,
                    dx: e.client_x() as f64 - origin_x,
                    dy: e.client_y() as f64 - origin_y,
                    start_x: e.client_x() as f64,
                    start_y: e.client_y() as f64,
                    x: e.client_x() as f64,
                    y: e.client_y() as f64,
                    undock: !ui.floating,
                    moved: false,
                });

                true
            }
            Msg::DragMove(e) => {
                let Some(mut drag) = self.drag else {
                    return false;
                };

                if !drag.moved {
                    let moved_x = (e.client_x() as f64 - drag.start_x).abs();
                    let moved_y = (e.client_y() as f64 - drag.start_y).abs();

                    if moved_x < DRAG_THRESHOLD && moved_y < DRAG_THRESHOLD {
                        return false;
                    }

                    drag.moved = true;
                }

                drag.x = e.client_x() as f64;
                drag.y = e.client_y() as f64;
                self.drag = Some(drag);

                if self.ui(drag.id).floating && drag.from == DragFrom::Titlebar {
                    let mut ui = self.ui(drag.id);
                    let (viewport_width, viewport_height) = viewport_size();
                    ui.x = (drag.x - drag.dx).clamp(0.0, (viewport_width - ui.width).max(0.0));
                    ui.y = (drag.y - drag.dy).clamp(0.0, (viewport_height - ui.height).max(0.0));
                    self.set_ui(drag.id, ui);
                }

                self.dock_target = self.dock_target_at(drag.id, drag.x, drag.y);
                true
            }
            Msg::DragEnd(allow_dock) => {
                let drag = self.drag.take();
                let dock_target = self.dock_target.take();
                self.drag_layout = None;

                if let Some(drag) = drag {
                    let carried = match drag.from {
                        DragFrom::Titlebar => {
                            self.group_members(Group::of(drag.id, &self.ui(drag.id)))
                        }
                        DragFrom::Tab => vec![drag.id],
                    };

                    let placed = match dock_target.filter(|_| allow_dock) {
                        Some(DockTarget::Stay) => false,
                        Some(DockTarget::Stack { side, index }) => {
                            let stacks = self.docked_stacks(side, Some(drag.id));
                            dock_window_at(&mut self.windows, side, stacks, &carried, index);
                            self.dirty
                                .borrow_mut()
                                .extend(docked_ids(&self.windows, side));
                            true
                        }
                        Some(DockTarget::Tab { group, index }) => {
                            let mut group = group;

                            for (offset, member) in carried.iter().copied().enumerate() {
                                self.join_group(member, group, index + offset);

                                group = Group::of(member, &self.ui(member));
                            }

                            true
                        }
                        None if allow_dock
                            && drag.moved
                            && (drag.undock
                                || (drag.from == DragFrom::Tab
                                    && self.ui(drag.id).region.is_some())) =>
                        {
                            self.float_at(drag, &carried);
                            true
                        }
                        None => allow_dock && drag.moved && self.ui(drag.id).floating,
                    };

                    if placed {
                        self.mark_arranged(drag.id, true);
                    }

                    self.dirty.borrow_mut().insert(drag.id);
                    self.persist_dirty();
                }

                drag.is_some()
            }
            Msg::ResizeStart(id, edges, e) => {
                let ui = self.ui(id);

                if !ui.floating {
                    return false;
                }

                e.prevent_default();
                e.stop_propagation();
                self.drag = None;
                self.drag_layout = None;
                self.dock_resize = None;
                self.stack_resize = None;
                self.dock_target = None;

                self.raise(id);

                let ui = self.ui(id);
                self.resize = Some(Resize {
                    id,
                    edges,
                    start_x: e.client_x() as f64,
                    start_y: e.client_y() as f64,
                    start_ui: ui,
                });
                true
            }
            Msg::ResizeMove(e) => {
                let Some(resize) = self.resize.clone() else {
                    return false;
                };

                let ui = resize.start_ui.resized(
                    resize.edges,
                    e.client_x() as f64 - resize.start_x,
                    e.client_y() as f64 - resize.start_y,
                    viewport_size(),
                );
                self.set_ui(resize.id, ui);
                true
            }
            Msg::ResizeEnd => {
                let was = self.resize.take();
                if was.is_some() {
                    self.persist_dirty();
                }
                was.is_some()
            }
            Msg::DockResizeStart(side, e) => {
                let Some(start_percent) = self.dock_width(side) else {
                    return false;
                };

                e.prevent_default();
                e.stop_propagation();
                self.drag = None;
                self.drag_layout = None;
                self.resize = None;
                self.stack_resize = None;
                self.dock_target = None;

                self.dock_resize = Some(DockResize {
                    side,
                    start_x: e.client_x() as f64,
                    start_percent,
                });
                true
            }
            Msg::EvenDock(side) => {
                self.dock_resize = None;

                let Some(index) = side.width_index() else {
                    return false;
                };

                if self.dock_widths[index] == DEFAULT_DOCK_PERCENT {
                    return false;
                }

                self.dock_widths[index] = DEFAULT_DOCK_PERCENT;
                self.persist_dock(side);
                true
            }
            Msg::EvenStacks(side, index) => {
                self.stack_resize = None;

                let stacks = self.docked_stacks(side, None);

                let mut evened = false;

                for index in [index, index + 1] {
                    let Some(id) = stacks.get(index).and_then(|stack| stack.first()).copied()
                    else {
                        continue;
                    };

                    if self.ui(id).share.is_none() {
                        continue;
                    }

                    let mut ui = self.ui(id);
                    ui.share = None;
                    self.set_ui(id, ui);
                    evened = true;
                }

                if evened {
                    self.persist_dirty();
                }

                evened
            }
            Msg::DockResizeMove(e) => {
                let Some(resize) = self.dock_resize else {
                    return false;
                };

                let Some(index) = resize.side.width_index() else {
                    return false;
                };

                self.dock_widths[index] = resized_dock(
                    resize.side,
                    resize.start_percent,
                    e.client_x() as f64 - resize.start_x,
                    viewport_size().0,
                );
                true
            }
            Msg::ResetLayout => {
                let layout = self.shipped();

                for id in self.windows.keys().copied().collect::<Vec<_>>() {
                    if !layout.windows.contains_key(&id) {
                        self.forget(id);
                    }
                }

                for (id, window) in layout.windows {
                    self.windows.insert(id, window);
                }

                self.dock_widths = layout.dock_widths;
                self.publish_open();
                self.dirty_all();
                self.persist_dirty();
                self.persist_layout();
                true
            }
            Msg::DockResizeEnd => {
                let Some(resize) = self.dock_resize.take() else {
                    return false;
                };

                self.persist_dock(resize.side);
                true
            }
            Msg::StackResizeStart(side, index, e) => {
                let stacks = self.docked_stacks(side, None);
                let shares = self.shares_in(&stacks);

                let (Some(&above), Some(&below)) = (shares.get(index), shares.get(index + 1))
                else {
                    return false;
                };

                e.prevent_default();
                e.stop_propagation();
                self.drag = None;
                self.drag_layout = None;
                self.resize = None;
                self.dock_resize = None;
                self.dock_target = None;

                self.stack_resize = Some(StackResize {
                    side,
                    index,
                    start_y: e.client_y() as f64,
                    start_shares: (above, below),
                });
                true
            }
            Msg::StackResizeMove(e) => {
                let Some(resize) = self.stack_resize else {
                    return false;
                };

                let stacks = self.docked_stacks(resize.side, None);

                let height = stacks
                    .first()
                    .and_then(|stack| self.front_of(stack))
                    .and_then(|id| self.window_ref(id).cast::<HtmlElement>())
                    .and_then(|el| el.parent_element())
                    .map(|el| el.get_bounding_client_rect().height())
                    .unwrap_or_else(|| viewport_size().1);

                let start = [resize.start_shares.0, resize.start_shares.1];

                let Some((above, below)) =
                    resized_stack(&start, 0, e.client_y() as f64 - resize.start_y, height)
                else {
                    return false;
                };

                for (index, share) in [(resize.index, above), (resize.index + 1, below)] {
                    let Some(id) = stacks.get(index).and_then(|stack| stack.first()).copied()
                    else {
                        continue;
                    };

                    let mut ui = self.ui(id);
                    ui.share = Some(share);
                    self.set_ui(id, ui);
                }

                true
            }
            Msg::StackResizeEnd => {
                let was = self.stack_resize.take();
                if was.is_some() {
                    self.persist_dirty();
                }
                was.is_some()
            }
            Msg::Close(id) => {
                self.close_window(id);
                true
            }
            Msg::CloseGroup(id) => {
                let group = Group::of(id, &self.ui(id));

                let members = self
                    .group_members(group)
                    .into_iter()
                    .filter_map(|member| self.kind(member))
                    .collect::<Vec<_>>();

                self.window_menu = None;

                for kind in members {
                    self.close_window(kind);
                }

                true
            }
            Msg::CloseOthers(id) => {
                let group = Group::of(id, &self.ui(id));

                let others = self
                    .group_members(group)
                    .into_iter()
                    .filter(|&member| member != id)
                    .filter_map(|member| self.kind(member))
                    .collect::<Vec<_>>();

                self.window_menu = None;

                for kind in &others {
                    self.close_window(*kind);
                }

                true
            }
            Msg::ShowWindowMenu(id, e) => {
                e.prevent_default();
                e.stop_propagation();

                self.window_menu = Some((id, (e.client_x() as f64, e.client_y() as f64)));
                true
            }
            Msg::WindowMenuKey(id, e) => {
                let at = e
                    .target()
                    .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                    .map(|target| target.get_bounding_client_rect())
                    .map_or((0.0, 0.0), |rect| (rect.left(), rect.bottom()));

                self.window_menu = Some((id, at));
                true
            }
            Msg::HideWindowMenu => self.window_menu.take().is_some(),
            Msg::RefitTabs => true,
            Msg::TabsScrolled(front) => {
                let node = self.strip_ref(front);

                self.tab_rows
                    .get_mut(&front)
                    .is_some_and(|row| row.scrolled(&node))
            }
            Msg::WebSocketError(error) => {
                self.errors.emit(Error::from(error));
                false
            }
            Msg::SetPlayerTarget(target) => self.set_player_target(ctx, target),
            Msg::SetPlayerFeed(feed) => self.set_player_feed(ctx, feed),
            Msg::PlayerControl(command) => self.control_player(ctx, command),
            Msg::PlayerPoll => self.poll_player(ctx),
            Msg::PlayerState(token, revision, response) => {
                self.player_polled(ctx, token, revision, response)
            }
            Msg::PlayerLoaded(token, response) => self.player_loaded(ctx, token, response),
            Msg::PlayerMoved(token, from, response) => {
                self.player_moved(ctx, token, from, response)
            }
            Msg::PlayerRestored(token, response) => self.player_restored(ctx, token, response),
            Msg::PlayerControlled(token, revision, response) => {
                self.player_controlled(ctx, token, revision, response)
            }
            Msg::PlayerRetry => {
                if let Some(player) = &self.player {
                    if player.loading || player.pending.is_some() {
                        return false;
                    }
                    let changed = self.open_player(ctx, player.item, player.target());
                    if changed && let Some(player) = &mut self.player {
                        player.retrying = true;
                    }
                    changed
                } else {
                    false
                }
            }
            Msg::PlayerPeaks(token, tail) => self.apply_player_peaks(ctx, token, tail),
            Msg::PlayerWave(msg) => self.player_wave(ctx, msg),
            Msg::PlaylistLoad(item) => self.load_from_playlist(ctx, item),
            Msg::PlaylistAddLoaded => {
                let Some(item) = self.player.as_ref().map(|player| player.item) else {
                    return false;
                };

                let changed = self.add_to_playlist(item);
                self.persist_dirty();
                changed
            }
            Msg::PlaylistRemove(item) => self.remove_from_playlist(item),
            Msg::PlaylistDrag(item) => {
                self.playlist_dragging = item;

                if item.is_none() {
                    self.playlist_landing = None;
                }

                true
            }
            Msg::PlaylistDragOver(onto) => {
                if self.playlist_dragging.is_none() || self.playlist_landing == onto {
                    return false;
                }

                self.playlist_landing = onto;
                true
            }
            Msg::PlaylistDropOn(onto) => {
                self.playlist_landing = None;

                let Some(carried) = self.playlist_dragging.take() else {
                    return false;
                };

                self.move_in_playlist(carried, onto);
                true
            }
            Msg::PlaylistStep(item, step) => {
                let changed = self.step_in_playlist(item, step);

                if changed {
                    self.playlist_refocus = Some(item);
                }

                changed
            }
            Msg::PlaylistPlayThrough(on) => self.set_play_through(on),
            Msg::PlaylistShown(shown) => self.set_playlist_shown(shown),
            Msg::PlayerMenu(menu) => {
                if self.player_menu == menu {
                    return false;
                }

                self.player_menu = menu;
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let narrowed = self.narrowed();

        let mut floating = Vec::new();
        let mut maximized = Vec::new();

        let mut loose = self.loose_groups();

        if narrowed {
            for side in [DockSide::Left, DockSide::Right] {
                for stack in self.docked_stacks(side, None) {
                    let Some(&first) = stack.first() else {
                        continue;
                    };

                    loose.push((Group::of(first, &self.ui(first)), stack));
                }
            }
        }

        for (group, stack) in loose {
            let Some(front) = self.front_of(&stack) else {
                continue;
            };

            let Some(window) = self.windows.get(&front) else {
                continue;
            };

            let dropping = match self.dock_target {
                Some(DockTarget::Tab {
                    group: target,
                    index,
                }) if target == group => Some(index),
                _ => None,
            };

            let tabs = self.render_tabs(ctx, &stack, Some(front), dropping);
            let node = self.render_window(ctx, front, window, tabs, None);

            if window.ui.maximized || narrowed && !window.ui.floating {
                maximized.push(node);
            } else {
                floating.push(node);
            }
        }

        let catcher = if self.drag.is_some() {
            Some(html! {
                <div
                    key="drag-catcher"
                    class={class::WINDOW_DRAG_CATCHER}
                    onmousemove={ctx.link().callback(Msg::DragMove)}
                    onmouseup={ctx.link().callback(|_| Msg::DragEnd(true))}
                    onmouseleave={ctx.link().callback(|_| Msg::DragEnd(false))}
                />
            })
        } else if let Some(resize) = &self.resize {
            let edge = ResizeEdges::ALL
                .iter()
                .find_map(|(name, edges)| (*edges == resize.edges).then_some(*name))
                .unwrap_or("south-east");

            Some(html! {
                <div
                    key="drag-catcher"
                    class={classes!(class::WINDOW_DRAG_CATCHER, format!("livemix-window-resizing-{edge}"))}
                    onmousemove={ctx.link().callback(Msg::ResizeMove)}
                    onmouseup={ctx.link().callback(|_| Msg::ResizeEnd)}
                    onmouseleave={ctx.link().callback(|_| Msg::ResizeEnd)}
                />
            })
        } else if self.dock_resize.is_some() {
            Some(html! {
                <div
                    key="drag-catcher"
                    class={classes!(class::WINDOW_DRAG_CATCHER, class::WINDOW_RESIZING_WEST)}
                    onmousemove={ctx.link().callback(Msg::DockResizeMove)}
                    onmouseup={ctx.link().callback(|_| Msg::DockResizeEnd)}
                    onmouseleave={ctx.link().callback(|_| Msg::DockResizeEnd)}
                />
            })
        } else {
            self.stack_resize.map(|_| {
                html! {
                    <div
                        key="drag-catcher"
                        class={classes!(class::WINDOW_DRAG_CATCHER, class::WINDOW_RESIZING_SOUTH)}
                        onmousemove={ctx.link().callback(Msg::StackResizeMove)}
                        onmouseup={ctx.link().callback(|_| Msg::StackResizeEnd)}
                        onmouseleave={ctx.link().callback(|_| Msg::StackResizeEnd)}
                    />
                }
            })
        };

        let mut docks = DockSide::ALL.into_iter().map(|side| {
            let stacks = if narrowed && side.width_index().is_some() {
                Vec::new()
            } else {
                self.docked_stacks(side, None)
            };

            let slots = match self.dock_target {
                Some(DockTarget::Stack {
                    side: target,
                    index,
                }) if target == side => Some(index),
                _ => None,
            };

            let targeted = slots.is_some()
                || self
                    .dock_target
                    .and_then(|target| target.side(self))
                    .is_some_and(|target| target == side);

            let carried = self.drag.map(|drag| drag.id);

            let mark = slots.map(|slot| {
                let mut remaining = slot;

                for (index, stack) in stacks.iter().enumerate() {
                    if remaining == 0 {
                        return index;
                    }

                    if carried.is_some_and(|id| stack.len() == 1 && stack[0] == id) {
                        continue;
                    }

                    remaining -= 1;
                }

                stacks.len()
            });

            let (shares, region) = self.shares_around_drop(&stacks, mark);

            let divided =
                side != DockSide::Center || stacks.len() + usize::from(region.is_some()) > 1;

            let region = region.map(|share| {
                html! {
                    <div
                        key="drop-region"
                        class={class::WINDOW_DOCK_DROP_REGION}
                        style={divided.then(|| format!("flex: 0 0 {share}%;"))}
                    />
                }
            });

            let mut nodes = Vec::with_capacity(stacks.len() + 1);

            for (index, stack) in stacks.iter().enumerate() {
                if mark == Some(index) {
                    nodes.extend(region.clone());
                }

                let Some(front) = self.front_of(stack) else {
                    continue;
                };

                let Some(window) = self.windows.get(&front) else {
                    continue;
                };

                let group = Group::of(front, &window.ui);

                let dropping = match self.dock_target {
                    Some(DockTarget::Tab {
                        group: target,
                        index,
                    }) if target == group => Some(index),
                    _ => None,
                };

                let tabs = self.render_tabs(ctx, stack, Some(front), dropping);

                let share = divided.then(|| shares.get(index).copied()).flatten();

                nodes.push(self.render_window(ctx, front, window, tabs, share));

                if index + 1 < stacks.len() {
                    nodes.push(html! {
                        <div
                            key={format!("seam-{index}")}
                            class={classes!(
                                class::WINDOW_STACK_SEAM,
                                self.stack_resize
                                    .is_some_and(|resize| {
                                        resize.side == side && resize.index == index
                                    })
                                    .then_some(class::WINDOW_STACK_SEAM_ACTIVE),
                            )}
                            title={self.l10n.text("window-resize-stack")}
                            onmousedown={ctx.link().callback(move |e: MouseEvent| {
                                if e.detail() >= 2 {
                                    e.prevent_default();
                                    return Msg::EvenStacks(side, index);
                                }

                                Msg::StackResizeStart(side, index, e)
                            })}
                        />
                    });
                }
            }

            if mark.is_some_and(|index| index >= stacks.len()) {
                nodes.extend(region);
            }

            let occupied = !stacks.is_empty();

            let reserved = !occupied && self.dock_reserved(side);

            // The least width is handed to the stylesheet rather than set, which
            // holds it inside the page less the gap to the centre, so a page
            // narrower than it is filled instead of overrun.
            let style = self
                .dock_width(side)
                .map(|percent| {
                    format!(
                        "flex: 0 0 {percent}%; width: {percent}%; --dock-least: {MIN_DOCK_WIDTH}px;"
                    )
                });

            (occupied || targeted || reserved).then(|| {
                html! {
                    <div key={format!("dock-{side}")} class={classes!(stack(Gap::Tight), class::WINDOW_DOCK, side.class())} style={style}>
                        { for nodes }
                    </div>
                }
            })
        });

        let left = docks.next().flatten();
        let center = docks.next().flatten();
        let right = docks.next().flatten();

        let seam = |side: DockSide, present: bool| {
            present.then(|| {
                html! {
                    <div
                        key={format!("seam-{side}")}
                        class={classes!(
                            class::WINDOW_DOCK_SEAM,
                            side.seam_class(),
                            self.dock_resize
                                .is_some_and(|resize| resize.side == side)
                                .then_some(class::WINDOW_DOCK_SEAM_ACTIVE),
                        )}
                        title={self.l10n.text("window-resize-dock")}
                        onmousedown={ctx.link().callback(move |e: MouseEvent| {
                            if e.detail() >= 2 {
                                e.prevent_default();
                                return Msg::EvenDock(side);
                            }

                            Msg::DockResizeStart(side, e)
                        })}
                    />
                }
            })
        };

        let left_seam = seam(DockSide::Left, left.is_some());
        let right_seam = seam(DockSide::Right, right.is_some());

        let ghost = self
            .drag
            .filter(|drag| {
                drag.moved && !(self.ui(drag.id).floating && drag.from == DragFrom::Titlebar)
            })
            .and_then(|drag| Some((drag, self.kind(drag.id)?)))
            .map(|(drag, kind)| {
                html! {
                    <div
                        key="ghost"
                        class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::WINDOW_GHOST)}
                        style={format!("left: {}px; top: {}px;", drag.x, drag.y)}
                    >
                        {self.window_icon(kind)}
                        <span class={class::TAB_TEXT}>{self.window_title(kind)}</span>
                    </div>
                }
            });

        html! {
            <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Stretch, nowrap: true, ..Default::default() }.classes(), class::WORKSPACE_ROW)} ref={self.row_ref.clone()}>
                { left }
                <div key="center" class={classes!(ClusterProps { gap: Gap::None, justify: Justify::Start, align: Align::Stretch, nowrap: true, ..Default::default() }.classes(), class::WORKSPACE_CENTER)}>
                    { left_seam }
                    { center }
                    { right_seam }
                </div>
                { right }
                { for floating }
                { for maximized }
                { ghost }
                { catcher }
                { self.window_menu(ctx) }
                { self.window_portals(ctx) }
            </div>
        }
    }
}

/// Mark the band a window's menus stand in as `bare` while its page has put
/// none there, so the stylesheet draws no band. The pages portal their menus
/// into the host after the band is rendered, which only the host's own
/// children can say.
fn sync_bar(host: &web_sys::Element) {
    let Some(bar) = host.parent_element() else {
        return;
    };

    let _ = bar
        .class_list()
        .toggle_with_force(class::BARE, host.child_element_count() == 0);
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashMap};

    use api::{
        BusId, ChainHost, Direction, GlobalId, GraphLinkId, PluginId, PortId, SessionId, SnippetId,
        ValueExt,
    };

    use super::{
        Attack, ConfigTarget, DecodedLayout, DockSide, DspView, FIRST_VIEW, MIN_DOCK_WIDTH, Opened,
        PlayerItem, Release, ResizeEdges, RoutingAxis, RoutingEnd, RoutingFilter, RoutingKind,
        RoutingKinds, RoutingOrigin, RoutingSignal, RulesFilter, Section, SettingsTab, SurfaceId,
        WINDOW_VERSION, WinUi, Window, WindowKind, bring_to_front, decode_dock, decode_layout,
        decode_window, dock_insertion_index, dock_window_at, encode_dock, encode_layout,
        order_in_stack, resized_dock, resized_stack, sort_for_render, stack_shares,
        too_narrow_for_docks,
    };

    /// A stored payload, as the column holds it. Written as JSON because that is
    /// what livemix left behind; a value built in Rust would only test this build
    /// against itself.
    fn stored(json: &str) -> api::Value {
        api::value_from_json(json).expect("a payload is JSON")
    }

    fn window() -> WinUi {
        WinUi {
            floating: true,
            x: 100.0,
            y: 80.0,
            width: 600.0,
            height: 400.0,
            ..WinUi::default()
        }
    }

    /// One window in the shape it is stored in: a `Window` with everything
    /// about it, through its own row and back.
    fn roundtrip(window: &Window) -> Window {
        decode_window(&window.encode().unwrap()).unwrap()
    }

    /// **A patchbay row comes back as the matrix that swallowed it**, on the
    /// axis that side used to be. The windows are gone; the rows are not, and a
    /// kind nothing answers for is a row dropped — which costs somebody their
    /// whole workspace rather than one window of it.
    #[test]
    fn a_patchbay_row_comes_back_as_the_matrix() {
        let port = PortId::new(4);

        let envelope = Window {
            kind: WindowKind::Tracks,
            ui: window(),
            open: true,
        }
        .encode()
        .and_then(|value| value.to_json())
        .expect("a window payload is JSON");

        assert!(
            envelope.contains("\"kind\":\"tracks\""),
            "the kind is not spelled as expected: {envelope}"
        );

        let row = |kind: &str, port: Option<PortId>| {
            let swap = match port {
                Some(port) => format!("\"kind\":\"{kind}\",\"port\":\"{port}\""),
                None => format!("\"kind\":\"{kind}\""),
            };

            let json = envelope.replace("\"kind\":\"tracks\"", &swap);
            decode_window(&stored(&json)).expect("a patchbay row still decodes")
        };

        assert_eq!(
            row("graph-inputs", Some(port)).kind,
            WindowKind::Routing(RoutingFilter::port(Direction::Input, port)),
        );

        assert_eq!(
            row("graph-outputs", Some(port)).kind,
            WindowKind::Routing(RoutingFilter::port(Direction::Output, port)),
        );

        let whole = WindowKind::Routing(RoutingFilter::default());

        assert_eq!(row("graph-inputs", None).kind, whole);
        assert_eq!(row("graph-outputs", None).kind, whole);
    }

    /// **A window row written before the take player's feed moved comes back
    /// unset, not on Post-FX.** The field is left out when it holds its own
    /// default, and that default used to be `PostFaderEffects` -- so a row from
    /// the older frontend says nothing at all about the feed. Saying nothing
    /// has to read as "nobody chose", or the people who have had a layout the
    /// longest keep opening their player on the one feed no capture hears.
    #[test]
    fn a_layout_stored_before_the_feed_moved_opens_unset() {
        let player = |feed: api::Insertion| Window {
            kind: WindowKind::Player,
            ui: WinUi {
                player_feed: feed,
                ..window()
            },
            open: true,
        };

        let json = |feed: api::Insertion| {
            player(feed)
                .encode()
                .and_then(|value| value.to_json())
                .expect("a player payload is JSON")
        };

        let feed_of = |json: &str| {
            decode_window(&stored(json))
                .expect("a player row still decodes")
                .ui
                .player_feed
        };

        let chosen = json(api::Insertion::PostFaderEffects);

        assert!(
            chosen.contains("\"player-feed\":\"post-fx\""),
            "a Post-FX feed has to be written down now that it is a choice \
             like any other, or choosing it cannot survive a reload: {chosen}"
        );

        let unset = json(api::Insertion::Unknown);

        assert!(
            !unset.contains("player-feed"),
            "a feed nobody chose is the one that stays unwritten: {unset}"
        );

        let old = chosen
            .replace("\"player-feed\":\"post-fx\",", "")
            .replace(",\"player-feed\":\"post-fx\"", "");

        assert!(
            !old.contains("player-feed"),
            "the old shape is the row with no feed field at all: {old}"
        );

        assert_eq!(
            feed_of(&old),
            api::Insertion::Unknown,
            "a row from before the move still claims a feed nobody chose"
        );

        assert_eq!(
            feed_of(&old).take_player(),
            api::Insertion::PreFader,
            "that row's player opens where no capture can hear it"
        );

        for feed in api::Insertion::ALL {
            assert_eq!(
                feed_of(&json(feed)),
                feed,
                "a row that does carry a feed no longer comes back as it"
            );
        }
    }

    /// **Every keyed row a raw window can be aimed at survives its row.**
    #[test]
    fn a_window_row_keeps_which_stored_row_it_is_reading() {
        let port = PortId::new(4);
        let bus = BusId::new(5);

        for target in [
            api::RawTarget::Global,
            api::RawTarget::Session,
            api::RawTarget::Port { id: port },
            api::RawTarget::Bus { id: bus },
            api::RawTarget::Dca {
                id: api::DcaId::new(6),
            },
            api::RawTarget::Controller {
                id: api::ControllerId::new(13),
            },
            api::RawTarget::Send { bus, port },
            api::RawTarget::BusOutput { bus, port },
            api::RawTarget::DirectOut {
                from: port,
                to: PortId::new(7),
            },
            api::RawTarget::Plugin {
                host: ChainHost::Port { id: port },
                id: PluginId::new(8),
            },
            api::RawTarget::Plugin {
                host: ChainHost::Bus { id: bus },
                id: PluginId::new(9),
            },
            api::RawTarget::Track {
                id: api::TrackId::new(10),
            },
            api::RawTarget::Snippet {
                id: api::SnippetId::new(11),
            },
            api::RawTarget::Recording {
                id: api::RecordingId::new(12),
            },
        ] {
            let kind = WindowKind::Raw(target);

            let stored = roundtrip(&Window {
                kind,
                ui: window(),
                open: true,
            });

            assert_eq!(stored.kind, kind, "{target:?} did not survive its row");
        }
    }

    /// What a routing window and a mix window are each showing has to come back
    /// whole: a filter read back wrong is a window showing somebody else's
    /// routes.
    #[test]
    fn a_window_row_keeps_what_it_is_showing() {
        for kind in [
            WindowKind::Mix(FIRST_VIEW),
            WindowKind::Mix(api::MixId::new(9)),
            WindowKind::Rta,
            WindowKind::Settings,
            WindowKind::Config,
            WindowKind::Session,
            WindowKind::Dsp,
            WindowKind::Levels,
            WindowKind::Inspector,
            WindowKind::Controls,
            WindowKind::Rules(RulesFilter::All),
            WindowKind::Rules(RulesFilter::Port(PortId::new(3))),
            WindowKind::Rules(RulesFilter::Link(GraphLinkId::new(5))),
            WindowKind::Rules(RulesFilter::Device(GlobalId::new(7))),
            WindowKind::Rules(RulesFilter::Crossing {
                port: PortId::new(3),
                channel: None,
                end: api::crossing::Endpoints::Node {
                    id: GlobalId::new(7),
                },
            }),
            WindowKind::Rules(RulesFilter::Crossing {
                port: PortId::new(3),
                channel: Some(1),
                end: api::crossing::Endpoints::Port {
                    id: GlobalId::new(8),
                },
            }),
            WindowKind::Routing(RoutingFilter {
                from: RoutingEnd::Port(PortId::new(1)),
                to: RoutingEnd::Bus(BusId::new(3)),
                effect: None,
                chain: None,
                seed: None,
            }),
            WindowKind::Routing(RoutingFilter {
                from: RoutingEnd::Device(GlobalId::new(4)),
                to: RoutingEnd::Port(PortId::new(2)),
                effect: None,
                chain: None,
                seed: None,
            }),
            WindowKind::Routing(RoutingFilter::effect(
                ChainHost::Bus { id: BusId::new(2) },
                PluginId::new(21),
            )),
            WindowKind::Routing(RoutingFilter::chain(ChainHost::Port { id: PortId::new(6) })),
            WindowKind::Plugin(ChainHost::Port { id: PortId::new(7) }, PluginId::new(7)),
            WindowKind::Plugin(ChainHost::Bus { id: BusId::new(8) }, PluginId::new(8)),
        ] {
            let stored = roundtrip(&Window {
                kind,
                ui: window(),
                open: true,
            });

            assert_eq!(stored.kind, kind, "{kind:?}");
        }
    }

    #[test]
    fn a_window_row_keeps_geometry_placement_and_order() {
        let stored = roundtrip(&Window {
            kind: WindowKind::Plugin(ChainHost::Port { id: PortId::new(7) }, PluginId::new(7)),
            ui: WinUi {
                floating: false,
                dock: DockSide::Left,
                region: Some(api::RegionId::new(0x2a)),
                share: Some(42.0),
                sized: true,
                dock_order: 4,
                z: 8,
                arranged: true,
                ..window()
            },
            open: true,
        });

        assert!(!stored.ui.floating);
        assert!(stored.ui.sized);
        assert!(stored.ui.arranged);
        assert_eq!(stored.ui.dock, DockSide::Left);
        assert_eq!(stored.ui.region, Some(api::RegionId::new(0x2a)));
        assert_eq!(stored.ui.share, Some(42.0));
        assert_eq!(stored.ui.dock_order, 4);
        assert_eq!(stored.ui.z, 8);
        assert_eq!(stored.ui.width, 600.0);
        assert_eq!(stored.ui.height, 400.0);
    }

    /// Everything a window is aimed at lives on that window's own row and is
    /// written when it is: "there is one of each" is a rule the manager keeps by
    /// looking, not a property of how they are stored.
    /// A playlist stored before it could hold a recording listed bare take
    /// ids, and still reads as those takes; a recording is told apart by its
    /// prefix, never mistaken for a take with the same id.
    #[test]
    fn a_stored_playlist_entry_reads_as_a_take_or_a_recording() {
        let take = SnippetId::new(4);
        let recording = api::RecordingId::new(4);

        assert_eq!(take.to_string().parse(), Ok(PlayerItem::Take(take)));
        assert_eq!(
            PlayerItem::Recording(recording).to_string().parse(),
            Ok(PlayerItem::Recording(recording))
        );
        assert_ne!(
            PlayerItem::Recording(recording).to_string(),
            PlayerItem::Take(take).to_string()
        );
        assert_eq!("recording:".parse::<PlayerItem>(), Err(()));
    }

    #[test]
    fn a_window_row_keeps_what_it_is_aimed_at() {
        let stored = roundtrip(&Window {
            kind: WindowKind::Settings,
            ui: WinUi {
                settings_tab: SettingsTab::Audio,
                config_target: Some(ConfigTarget::BusInput(BusId::new(3), PortId::new(9))),
                session_target: Some(SessionId::new(7)),
                playlist: vec![
                    PlayerItem::Take(SnippetId::new(4)),
                    PlayerItem::Recording(api::RecordingId::new(5)),
                    PlayerItem::Take(SnippetId::new(2)),
                ],
                play_through: true,
                dsp_view: DspView {
                    span: 900,
                    end: Some(4_321),
                },
                rta_attack: Attack::Slow,
                rta_release: Release::Fast,
                section: Some(Section::Band(2)),
                ..window()
            },
            open: true,
        });

        assert_eq!(stored.ui.settings_tab, SettingsTab::Audio);
        assert_eq!(
            stored.ui.config_target,
            Some(ConfigTarget::BusInput(BusId::new(3), PortId::new(9)))
        );
        assert_eq!(stored.ui.session_target, Some(SessionId::new(7)));
        assert_eq!(
            stored.ui.playlist,
            vec![
                PlayerItem::Take(SnippetId::new(4)),
                PlayerItem::Recording(api::RecordingId::new(5)),
                PlayerItem::Take(SnippetId::new(2)),
            ]
        );
        assert!(stored.ui.play_through);
        assert_eq!(
            stored.ui.dsp_view,
            DspView {
                span: 900,
                end: Some(4_321)
            }
        );
        assert_eq!(stored.ui.rta_attack, Attack::Slow);
        assert_eq!(stored.ui.rta_release, Release::Fast);
        assert_eq!(stored.ui.section, Some(Section::Band(2)));
    }

    /// **Play through starts on**, for a desk with no player row and for a row
    /// written before the switch was stored, and an older row that stored it
    /// as on still reads as on.
    #[test]
    fn play_through_starts_on() {
        assert!(WinUi::default().play_through);

        let player = |ui: WinUi| Window {
            kind: WindowKind::Player,
            ui,
            open: true,
        };

        let envelope = player(window())
            .encode()
            .and_then(|value| value.to_json())
            .expect("a window payload is JSON");

        assert!(
            !envelope.contains("play-through"),
            "an unchanged switch is written: {envelope}"
        );

        let without = decode_window(&stored(&envelope)).expect("the row decodes");
        assert!(without.ui.play_through);

        let legacy = envelope.replace("\"kind\":", "\"play-through\":true,\"kind\":");
        assert_ne!(legacy, envelope);
        let legacy = decode_window(&stored(&legacy)).expect("an older row decodes");
        assert!(legacy.ui.play_through);
    }

    /// **Switching play through off survives a reload**, although on is the
    /// default and a default is otherwise left out of the row.
    #[test]
    fn play_through_switched_off_is_kept() {
        let stored = roundtrip(&Window {
            kind: WindowKind::Player,
            ui: WinUi {
                play_through: false,
                ..window()
            },
            open: true,
        });

        assert!(!stored.ui.play_through);
    }

    /// What an inspecting window has open. These name PipeWire globals rather
    /// than anything livemix hands out, so they are written as the plain numbers
    /// they print as everywhere else.
    #[test]
    fn a_window_row_keeps_what_an_inspecting_window_has_open() {
        let ui = WinUi {
            toggled: BTreeSet::from([GlobalId::new(42), GlobalId::new(7)]),
            ..window()
        };

        let payload = Window {
            kind: WindowKind::Inspector,
            ui: ui.clone(),
            open: true,
        }
        .encode()
        .unwrap();

        let json = payload.to_json().unwrap();

        assert!(
            json.contains("\"toggled\":[7,42]"),
            "a global is written as anything but the number it prints as: {json}"
        );

        let stored = decode_window(&payload).unwrap();
        assert_eq!(stored.ui.toggled, ui.toggled);
    }

    /// **Which field a port switch is stored in turns over with the axis**,
    /// because the direction it names does: the rows route from their inputs and
    /// the columns into their outputs, so `In` is the rows' own side and the
    /// columns' far one.
    #[test]
    fn a_port_switch_is_stored_as_the_side_of_the_axis_it_is() {
        let kinds = RoutingKinds::default()
            .toggled(RoutingAxis::From, RoutingKind::Ports(Direction::Input));

        assert!(!kinds.from.ports, "the rows' own side is their inputs");
        assert!(
            kinds.from.facing,
            "the rows' far side was turned off with it"
        );

        let kinds =
            RoutingKinds::default().toggled(RoutingAxis::To, RoutingKind::Ports(Direction::Input));

        assert!(
            kinds.to.ports,
            "the columns' own side was turned off with it"
        );
        assert!(!kinds.to.facing, "the columns' far side is their inputs");
    }

    /// **Whose a device is comes off the identifier livemix minted it with**,
    /// never off a property a hardware maker could also write. The daemon counts
    /// up from nothing, so an ordinary number is somebody else's device.
    #[test]
    fn who_made_a_device_is_read_off_its_identifier() {
        for id in [api::VIRTUAL_INSTRUMENT_NODE, api::VIRTUAL_INSTRUMENT_PORT] {
            assert_eq!(RoutingOrigin::of(id), RoutingOrigin::Internal, "{id}");
        }

        for id in [0u32, 1, 33, 1_000] {
            assert_eq!(
                RoutingOrigin::of(api::GlobalId::new(id)),
                RoutingOrigin::External,
                "{id} read as livemix's own"
            );
        }
    }

    /// **Only the device run holds both.** Every other end of the matrix is
    /// livemix's own doing, which is what makes the run redundant with the kind
    /// switches on a desk with no device of livemix's own on it.
    #[test]
    fn every_end_but_a_device_is_livemixs_own() {
        for kind in RoutingKind::ALL {
            assert_eq!(
                kind.origin(),
                (kind != RoutingKind::Devices).then_some(RoutingOrigin::Internal),
                "{kind:?}"
            );
        }
    }

    /// **A seed asks for both origins.** It names the kinds it wants drawn, and
    /// who made a thing is no part of that sentence - a seed left with neither
    /// would open a window drawing nothing at all.
    #[test]
    fn a_seed_asks_for_both_origins() {
        let seed = RoutingKinds::none();

        for axis in [RoutingAxis::From, RoutingAxis::To] {
            for origin in RoutingOrigin::ALL {
                assert!(seed.made(axis, origin), "{axis:?} {origin:?}");
            }
        }
    }

    /// **A wiring press asks for a different thing on each axis.**
    #[test]
    fn a_wiring_seed_answers_each_axis_on_its_own() {
        let filter = RoutingFilter::wiring(
            RoutingAxis::From,
            RoutingEnd::Port(PortId::new(4)),
            RoutingKind::Control(Direction::Output),
            &[RoutingKind::Devices],
            Some(RoutingSignal::Midi),
        );

        assert_eq!(filter.from, RoutingEnd::Port(PortId::new(4)));
        assert_eq!(filter.to, RoutingEnd::All, "the other axis is left whole");

        let seed = filter.seed.expect("a wiring press seeds the switches");

        assert!(seed.shows(RoutingAxis::From, RoutingKind::Control(Direction::Output)));
        assert!(!seed.from.audio && !seed.from.midi);
        assert!(!seed.from.buses && !seed.from.ports);

        assert!(
            seed.to.devices,
            "the devices are what there is to pick from"
        );
        assert!(seed.to.midi && !seed.to.audio);
        assert!(!seed.to.buses && !seed.to.ports);
    }

    /// **The mirror press is the same seed the other way round**, which is the
    /// one thing a per-axis seed has to get right: the pinned end and the
    /// machine swap sides, and nothing else about the two presses differs.
    #[test]
    fn the_control_press_pins_the_other_axis() {
        let filter = RoutingFilter::wiring(
            RoutingAxis::To,
            RoutingEnd::Port(PortId::new(4)),
            RoutingKind::Control(Direction::Input),
            &[RoutingKind::Devices],
            Some(RoutingSignal::Midi),
        );

        assert_eq!(filter.to, RoutingEnd::Port(PortId::new(4)));
        assert_eq!(filter.from, RoutingEnd::All);

        let seed = filter.seed.expect("a wiring press seeds the switches");

        assert!(seed.shows(RoutingAxis::To, RoutingKind::Control(Direction::Input)));
        assert!(!seed.to.audio && !seed.to.midi);

        assert!(seed.from.devices);
        assert!(seed.from.midi && !seed.from.audio);
    }

    /// How far a routing window has been unfolded, which used to be the
    /// component's alone: a stereo bus opened on one screen stayed collapsed on
    /// the screen beside it, and closing the window forgot the lot.
    #[test]
    fn a_window_row_keeps_what_a_routing_window_has_opened_out() {
        let open = BTreeSet::from([
            Opened::Channels {
                host: ChainHost::Bus { id: BusId::new(3) },
            },
            Opened::Effects {
                host: ChainHost::Port { id: PortId::new(9) },
                axis: RoutingAxis::From,
            },
            Opened::Effects {
                host: ChainHost::Port { id: PortId::new(9) },
                axis: RoutingAxis::To,
            },
        ]);

        let payload = Window {
            kind: WindowKind::Routing(RoutingFilter::default()),
            ui: WinUi {
                routing_open: open.clone(),
                ..window()
            },
            open: true,
        }
        .encode()
        .unwrap();

        let json = payload.to_json().unwrap();

        assert!(
            json.contains("\"channels\"") && json.contains("\"effects\""),
            "an opened part is written as anything but the word for it: {json}"
        );

        let stored = decode_window(&payload).unwrap();
        assert_eq!(stored.ui.routing_open, open);
    }

    /// A closed window keeps its row, which is what lets reopening one put it
    /// back where it was left rather than positioning it afresh.
    #[test]
    fn a_closed_window_is_stored_as_closed_rather_than_forgotten() {
        let stored = roundtrip(&Window {
            kind: WindowKind::Settings,
            ui: window(),
            open: false,
        });

        assert!(!stored.open);
        assert_eq!(stored.ui.x, 100.0);
    }

    /// A row this build would read wrongly is not read at all; being one row of
    /// many, that costs the window it describes rather than the arrangement
    /// around it.
    #[test]
    fn a_window_row_this_build_would_read_wrongly_is_not_read_at_all() {
        let payload = Window {
            kind: WindowKind::Settings,
            ui: window(),
            open: true,
        }
        .encode()
        .unwrap();

        assert!(decode_window(&payload).is_some());

        let json = payload.to_json().unwrap();

        let ahead = json.replace(
            &format!("\"version\":{WINDOW_VERSION}"),
            &format!("\"version\":{}", WINDOW_VERSION + 1),
        );

        assert_ne!(ahead, json, "the version is not spelled as expected");
        assert!(decode_window(&stored(&ahead)).is_none());
        assert!(decode_window(&stored("{}")).is_none());
    }

    /// Once the windows and the dock widths have rows of their own, `layout`
    /// holds one fact and no values: that this session has been arranged.
    #[test]
    fn the_layout_says_only_that_the_session_has_been_arranged() {
        let payload = encode_layout().unwrap();

        assert!(decode_layout(&payload));

        let json = payload.to_json().unwrap();

        for absent in ["windows", "dock", "percent"] {
            assert!(
                !json.contains(absent),
                "{absent} is a row of its own now: {json}"
            );
        }
    }

    /// A side dock's share, as its own row: a bare number rather than an
    /// envelope around one, and clamped on the way back in against the viewport
    /// it is being read into.
    #[test]
    fn a_dock_row_is_the_number_and_nothing_else() {
        let payload = encode_dock(30.0).unwrap();

        assert_eq!(payload.to_json().unwrap(), "30.0");
        assert_eq!(decode_dock(DockSide::Left, &payload), Some(30.0));

        assert_eq!(
            decode_dock(DockSide::Left, &encode_dock(f64::NAN).unwrap()),
            Some(super::DEFAULT_DOCK_PERCENT)
        );
        assert_eq!(decode_dock(DockSide::Left, &stored("\"wide\"")), None);
    }

    /// A dock width stored in pixels would read as a percentage, where `600` is
    /// the whole screen. Version 6 no longer holds the windows at all.
    #[test]
    fn a_layout_this_build_would_read_wrongly_is_not_read_at_all() {
        assert!(!decode_layout(&stored(
            r#"{"version":1,"windows":[],"dock_width":600.0}"#
        )));
        assert!(!decode_layout(&stored(r#"{"version":2,"windows":[]}"#)));
        assert!(!decode_layout(&stored(r#"{"version":3,"windows":[]}"#)));
        assert!(!decode_layout(&stored(
            r#"{"version":4,"windows":[],"rta_release":"fast"}"#
        )));
        assert!(!decode_layout(&stored(r#"{"version":5,"windows":[]}"#)));
    }

    /// A workspace nobody has arranged holds one mixer, which is what a session
    /// that has never been looked at comes up showing. A *stored* layout with no
    /// window rows beside it is a workspace somebody emptied, which is a
    /// different thing.
    #[test]
    fn a_workspace_nobody_has_arranged_holds_one_mixer() {
        let default = DecodedLayout::default();

        assert_eq!(default.dock_widths, [super::DEFAULT_DOCK_PERCENT; 2]);

        let kinds = default
            .windows
            .values()
            .map(|window| window.kind)
            .collect::<Vec<_>>();

        assert_eq!(kinds, vec![WindowKind::Mix(FIRST_VIEW)]);
        assert!(default.windows.values().all(|window| window.open));
    }

    #[test]
    fn every_window_opens_docked() {
        for id in [
            WindowKind::Mix(FIRST_VIEW),
            WindowKind::Rta,
            WindowKind::Settings,
            WindowKind::Routing(RoutingFilter::default()),
            WindowKind::Rules(RulesFilter::All),
            WindowKind::Tracks,
        ] {
            assert!(!id.default_ui().floating);
        }
    }

    /// **The take player is the one window that opens floating on its own**,
    /// instead of as another tab of whatever already stands in its dock.
    #[test]
    fn only_the_take_player_opens_floating() {
        assert!(WindowKind::Player.opens_floating());

        for id in [
            WindowKind::Mix(FIRST_VIEW),
            WindowKind::Config,
            WindowKind::Settings,
            WindowKind::Tracks,
            WindowKind::Logs,
        ] {
            assert!(!id.opens_floating(), "{id:?} opens floating");
        }
    }

    /// The centre is for whatever wants the whole of the room: the surface, the
    /// wide matrices that are read across, and the rules, which are lines read
    /// whole. Everything else is a panel beside it.
    #[test]
    fn the_centre_takes_the_surface_and_the_matrices() {
        for id in [
            WindowKind::Mix(FIRST_VIEW),
            WindowKind::Surface(SurfaceId::new(1)),
            WindowKind::Routing(RoutingFilter::default()),
            WindowKind::Rules(RulesFilter::All),
            WindowKind::Tracks,
        ] {
            assert_eq!(id.default_ui().dock, DockSide::Center);
        }

        assert_eq!(
            WindowKind::Routing(RoutingFilter::default())
                .default_ui()
                .dock,
            DockSide::Center,
        );

        for id in [WindowKind::Rta, WindowKind::Settings] {
            assert_eq!(id.default_ui().dock, DockSide::Right);
        }

        for id in [
            WindowKind::Mix(FIRST_VIEW),
            WindowKind::Rta,
            WindowKind::Settings,
        ] {
            assert_eq!(id.default_ui().share, None, "{id:?}");
            assert_eq!(id.default_ui().region, None, "{id:?}");
        }
    }

    /// The analyzer is up whenever something is being analyzed, so its `open`
    /// flag is written like every other window's and simply never read; see
    /// `derived_presence`.
    #[test]
    fn the_analyzer_is_the_one_window_whose_presence_is_derived() {
        assert!(super::derived_presence(WindowKind::Rta));

        for kind in [
            WindowKind::Mix(FIRST_VIEW),
            WindowKind::Settings,
            WindowKind::Dsp,
        ] {
            assert!(!super::derived_presence(kind), "{kind:?}");
        }
    }

    /// Every key in the payload is kebab-case, which cannot be seen from the
    /// types: a field added without the rename on the container goes out in
    /// Rust's spelling and is read back by nothing.
    #[test]
    fn a_stored_window_spells_its_keys_in_kebab_case() {
        let payload = Window {
            kind: WindowKind::Settings,
            ui: WinUi {
                settings_tab: SettingsTab::Audio,
                dock_order: 2,
                rta_attack: Attack::Medium,
                rta_release: Release::Medium,
                dsp_view: DspView {
                    span: DspView::default().span + 1,
                    ..DspView::default()
                },
                ..WindowKind::Settings.default_ui()
            },
            open: true,
        }
        .encode()
        .and_then(|value| value.to_json())
        .unwrap();

        for key in [
            "rta-attack",
            "rta-release",
            "dsp-view",
            "settings-tab",
            "dock-order",
        ] {
            assert!(payload.contains(&format!("\"{key}\"")), "missing {key}");
        }

        assert!(
            !payload.contains('_'),
            "a key is still spelled with one: {payload}"
        );
    }

    /// Each side dock has its own handle on the edge it shares with the centre,
    /// so the same drag grows one where it would shrink the other, and neither
    /// number says anything about the other's.
    #[test]
    fn each_side_dock_tracks_its_own_inner_edge() {
        assert_eq!(resized_dock(DockSide::Left, 30.0, 192.0, 1920.0), 40.0);
        assert_eq!(resized_dock(DockSide::Left, 30.0, -192.0, 1920.0), 20.0);
        assert_eq!(resized_dock(DockSide::Right, 30.0, -192.0, 1920.0), 40.0);
        assert_eq!(resized_dock(DockSide::Right, 30.0, 192.0, 1920.0), 20.0);
    }

    #[test]
    fn a_dock_is_never_too_narrow_to_use_nor_wide_enough_to_take_the_workspace() {
        assert_eq!(
            resized_dock(DockSide::Right, 30.0, 1920.0, 1920.0),
            320.0 / 1920.0 * 100.0
        );
        assert_eq!(
            resized_dock(DockSide::Right, 30.0, -1920.0, 1920.0),
            (1920.0 - 240.0) / 1920.0 * 100.0
        );
    }

    /// A phone is too narrow for any side dock beside a usable centre, and a
    /// page that fits one side dock can still be too narrow for two. Nothing
    /// docked at the sides is never too narrow.
    #[test]
    fn side_docks_give_way_where_they_and_the_centre_do_not_fit() {
        assert!(too_narrow_for_docks(320.0, 1));
        assert!(too_narrow_for_docks(577.0, 1));
        assert!(!too_narrow_for_docks(578.0, 1));
        assert!(too_narrow_for_docks(800.0, 2));
        assert!(!too_narrow_for_docks(904.0, 2));
        assert!(!too_narrow_for_docks(320.0, 0));
    }

    /// The share is the stored quantity, so the same number means a narrower
    /// dock on a narrower screen without anything having to be recalculated -
    /// except where the narrower screen would sit the dock under
    /// `MIN_DOCK_WIDTH`, which a press renormalizes.
    #[test]
    fn a_stored_share_survives_a_resize_and_a_press_that_never_moved() {
        assert_eq!(resized_dock(DockSide::Right, 30.0, 0.0, 1920.0), 30.0);
        assert_eq!(resized_dock(DockSide::Right, 30.0, 0.0, 1280.0), 30.0);
        assert_eq!(
            resized_dock(DockSide::Right, 30.0, 0.0, 800.0),
            MIN_DOCK_WIDTH / 800.0 * 100.0
        );

        assert_eq!(
            resized_dock(DockSide::Right, 30.0, 1920.0, 1280.0),
            MIN_DOCK_WIDTH / 1280.0 * 100.0
        );
    }

    /// Equal shares until a divider is dragged, which is the whole rule: one box
    /// fills the side, two take half each, and a box that has been given a share
    /// keeps it while the rest divide what is left.
    #[test]
    fn a_side_dock_is_divided_equally_between_the_boxes_in_it() {
        assert_eq!(stack_shares(&[]), Vec::<f64>::new());
        assert_eq!(stack_shares(&[None]), vec![100.0]);
        assert_eq!(stack_shares(&[None, None]), vec![50.0, 50.0]);
        assert_eq!(stack_shares(&[None, None, None]).len(), 3);

        assert_eq!(stack_shares(&[Some(70.0), None]), vec![70.0, 30.0]);

        let three = stack_shares(&[Some(50.0), None, None]);
        assert_eq!(three, vec![50.0, 25.0, 25.0]);
        assert!((three.iter().sum::<f64>() - 100.0).abs() < 1e-9);
    }

    /// A divider moves the seam between two boxes and touches nothing else, so
    /// what it takes from one it gives to the other and the column still adds up.
    #[test]
    fn a_divider_moves_what_two_boxes_hold_between_them() {
        let shares = [50.0, 50.0];

        let (above, below) = resized_stack(&shares, 0, 108.0, 1080.0).unwrap();
        assert_eq!((above, below), (60.0, 40.0));

        let (above, below) = resized_stack(&shares, 0, 10_000.0, 1080.0).unwrap();
        assert_eq!(above, 100.0 - super::MIN_STACK_PERCENT);
        assert_eq!(below, super::MIN_STACK_PERCENT);

        assert_eq!(resized_stack(&shares, 1, 10.0, 1080.0), None);
    }

    /// A floating window is placed against the viewport, and its titlebar is the
    /// only thing that can move it, so one left off the edge by a resize is not
    /// merely hidden: it can never be reached again.
    #[test]
    fn shrinking_the_viewport_pushes_a_floating_window_back_into_it() {
        let ui = WinUi {
            floating: true,
            x: 1500.0,
            y: 900.0,
            width: 600.0,
            height: 400.0,
            ..WinUi::default()
        }
        .contained((800.0, 600.0));

        assert_eq!((ui.x, ui.y), (200.0, 200.0));
        assert_eq!((ui.width, ui.height), (600.0, 400.0));

        let ui = ui.contained((400.0, 300.0));
        assert_eq!((ui.x, ui.y), (0.0, 0.0));
        assert_eq!((ui.width, ui.height), (400.0, 300.0));
    }

    /// Popping out puts a window in the middle of the screen at the size it asks
    /// for, but never over a size that was set by hand.
    #[test]
    fn popping_out_centres_the_window_and_uses_its_hint_until_one_is_set_by_hand() {
        let ui = WinUi::default().centered((800.0, 600.0), (1920.0, 1080.0));

        assert_eq!((ui.width, ui.height), (800.0, 600.0));
        assert_eq!((ui.x, ui.y), (560.0, 240.0));
        assert!(ui.floating);

        let ui = WinUi {
            sized: true,
            width: 500.0,
            height: 300.0,
            ..WinUi::default()
        }
        .centered((800.0, 600.0), (1920.0, 1080.0));

        assert_eq!((ui.width, ui.height), (500.0, 300.0));
        assert_eq!((ui.x, ui.y), (710.0, 390.0));
    }

    /// A window dragged out of the centre asks for the whole screen, and floating
    /// it at that size would cover everything it was pulled off.
    #[test]
    fn a_window_pulled_out_of_the_centre_never_arrives_filling_the_screen() {
        let ui = WinUi::default().centered((1920.0, 1080.0), (1920.0, 1080.0));

        assert_eq!((ui.width, ui.height), (1440.0, 810.0));
        assert_eq!((ui.x, ui.y), (240.0, 135.0));
    }

    /// The cap is on the *hint*, not on the window: a size set by hand is the
    /// answer rather than a guess, and is kept whatever it is.
    #[test]
    fn a_size_set_by_hand_is_never_capped() {
        let ui = WinUi {
            sized: true,
            width: 1900.0,
            height: 1000.0,
            ..WinUi::default()
        }
        .centered((400.0, 300.0), (1920.0, 1080.0));

        assert_eq!((ui.width, ui.height), (1900.0, 1000.0));
    }

    /// A window in the map, showing something, with a placement.
    fn placed(id: u64, kind: WindowKind, ui: WinUi) -> (api::WindowId, Window) {
        (
            api::WindowId::new(id),
            Window {
                kind,
                ui,
                open: true,
            },
        )
    }

    #[test]
    fn focusing_compacts_order_and_places_selected_window_last() {
        let rta = api::WindowId::new(1);
        let plugin = api::WindowId::new(2);

        let mut windows = HashMap::from([
            placed(1, WindowKind::Rta, WinUi { z: 100, ..window() }),
            placed(
                2,
                WindowKind::Plugin(ChainHost::Port { id: PortId::new(7) }, PluginId::new(7)),
                WinUi { z: 200, ..window() },
            ),
        ]);

        bring_to_front(&mut windows, rta);

        assert_eq!(windows[&plugin].ui.z, 0);
        assert_eq!(windows[&rta].ui.z, 1);
    }

    /// A window that is not there cannot be brought forward. It used to be
    /// conjured with its defaults, which is a window appearing out of a focus.
    #[test]
    fn focusing_a_window_that_is_not_there_does_nothing() {
        let mut windows = HashMap::from([placed(1, WindowKind::Rta, window())]);

        assert!(!bring_to_front(&mut windows, api::WindowId::new(9)));
        assert_eq!(windows.len(), 1);
    }

    #[test]
    fn stacking_changes_do_not_reorder_docked_windows() {
        let mut present = vec![
            placed(
                2,
                WindowKind::Plugin(ChainHost::Port { id: PortId::new(7) }, PluginId::new(7)),
                WinUi {
                    dock_order: 0,
                    z: 10,
                    ..window()
                },
            ),
            placed(
                1,
                WindowKind::Rta,
                WinUi {
                    dock_order: 1,
                    z: 0,
                    ..window()
                },
            ),
        ];

        sort_for_render(&mut present);

        assert_eq!(
            present.into_iter().map(|(id, _)| id).collect::<Vec<_>>(),
            vec![api::WindowId::new(2), api::WindowId::new(1)]
        );
    }

    /// One number runs across the whole dock, so two tabs above a single box
    /// number 0, 1, 2: boxes order by their first number and tabs by their own.
    #[test]
    fn a_window_joining_a_box_renumbers_the_dock_around_it() {
        let first = api::WindowId::new(1);
        let joining = api::WindowId::new(2);
        let below = api::WindowId::new(3);

        let mut windows = HashMap::from([
            placed(1, WindowKind::Rta, WinUi { ..window() }),
            placed(
                2,
                WindowKind::Plugin(ChainHost::Port { id: PortId::new(7) }, PluginId::new(7)),
                WinUi { ..window() },
            ),
            placed(
                3,
                WindowKind::Plugin(ChainHost::Port { id: PortId::new(8) }, PluginId::new(8)),
                WinUi { ..window() },
            ),
        ]);

        order_in_stack(
            &mut windows,
            DockSide::Right,
            vec![vec![first], vec![below]],
            joining,
            0,
            1,
        );

        assert_eq!(windows[&first].ui.dock_order, 0);
        assert_eq!(windows[&joining].ui.dock_order, 1);
        assert_eq!(windows[&below].ui.dock_order, 2);
        assert_eq!(windows[&joining].ui.dock, DockSide::Right);
    }

    /// A window leaving the box it was in empties that box, and an empty box is
    /// no longer a place in the column: the ones under it move up rather than
    /// leaving a hole nothing can be dropped into.
    #[test]
    fn a_box_emptied_by_the_window_leaving_it_stops_being_a_place() {
        let alone = api::WindowId::new(1);
        let host = api::WindowId::new(2);

        let mut windows = HashMap::from([
            placed(1, WindowKind::Rta, WinUi { ..window() }),
            placed(
                2,
                WindowKind::Plugin(ChainHost::Port { id: PortId::new(7) }, PluginId::new(7)),
                WinUi { ..window() },
            ),
        ]);

        order_in_stack(
            &mut windows,
            DockSide::Right,
            vec![vec![alone], vec![host]],
            alone,
            1,
            0,
        );

        assert_eq!(windows[&alone].ui.dock_order, 0);
        assert_eq!(windows[&host].ui.dock_order, 1);
    }

    #[test]
    fn docking_at_a_position_compacts_and_persists_dock_order() {
        let first = api::WindowId::new(1);
        let inserted = api::WindowId::new(2);
        let last = api::WindowId::new(3);

        let mut windows = HashMap::from([
            placed(
                1,
                WindowKind::Rta,
                WinUi {
                    floating: false,
                    dock_order: 20,
                    ..window()
                },
            ),
            placed(
                2,
                WindowKind::Plugin(ChainHost::Port { id: PortId::new(7) }, PluginId::new(7)),
                WinUi {
                    floating: true,
                    dock_order: 30,
                    ..window()
                },
            ),
            placed(
                3,
                WindowKind::Plugin(ChainHost::Port { id: PortId::new(8) }, PluginId::new(8)),
                WinUi {
                    floating: false,
                    dock_order: 40,
                    ..window()
                },
            ),
        ]);

        dock_window_at(
            &mut windows,
            DockSide::Right,
            vec![vec![first], vec![last]],
            &[inserted],
            1,
        );

        assert_eq!(windows[&first].ui.dock_order, 0);
        assert_eq!(windows[&inserted].ui.dock_order, 1);
        assert_eq!(windows[&last].ui.dock_order, 2);
        assert!(!windows[&inserted].ui.floating);
        assert_eq!(windows[&inserted].ui.region, None);
    }

    /// Dropping into the other dock is a move, not a copy: the window is what
    /// carries which dock it is in, so the drop has to write it.
    #[test]
    fn dropping_into_a_dock_moves_the_window_to_that_side() {
        let rta = api::WindowId::new(1);
        let mut windows = HashMap::from([placed(1, WindowKind::Rta, window())]);

        dock_window_at(&mut windows, DockSide::Left, Vec::new(), &[rta], 0);

        assert_eq!(windows[&rta].ui.dock, DockSide::Left);
        assert!(!windows[&rta].ui.floating);
    }

    #[test]
    fn dock_position_uses_each_windows_vertical_midpoint() {
        let midpoints = [100.0, 300.0, 500.0];

        assert_eq!(dock_insertion_index(50.0, &midpoints), 0);
        assert_eq!(dock_insertion_index(100.0, &midpoints), 1);
        assert_eq!(dock_insertion_index(450.0, &midpoints), 2);
        assert_eq!(dock_insertion_index(600.0, &midpoints), 3);
    }

    #[test]
    fn resizing_from_left_moves_the_edge_and_keeps_the_right_fixed() {
        let resized = window().resized(
            ResizeEdges::new(true, false, false, false),
            120.0,
            0.0,
            (1920.0, 1080.0),
        );

        assert_eq!(resized.x, 220.0);
        assert_eq!(resized.width, 480.0);
        assert_eq!(resized.x + resized.width, 700.0);
    }

    #[test]
    fn resizing_from_top_left_respects_minimum_size() {
        let resized = window().resized(
            ResizeEdges::new(true, false, true, false),
            1000.0,
            1000.0,
            (1920.0, 1080.0),
        );

        assert_eq!(resized.width, super::MIN_FLOATING_WIDTH);
        assert_eq!(resized.height, super::MIN_FLOATING_HEIGHT);
        assert_eq!(resized.x + resized.width, 700.0);
        assert_eq!(resized.y + resized.height, 480.0);
    }

    #[test]
    fn resizing_right_and_bottom_stays_inside_the_viewport() {
        let resized = window().resized(
            ResizeEdges::new(false, true, false, true),
            5000.0,
            5000.0,
            (1280.0, 720.0),
        );

        assert_eq!(resized.width, 1180.0);
        assert_eq!(resized.height, 640.0);
    }
}
