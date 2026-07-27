//! A small window manager for the top-right of the app, modelled on the X32's
//! on-screen display area.
//!
//! [`WindowManager`] hosts a set of panels that live *docked* in a top-right
//! region and can be *popped out* into a floating, draggable window (and popped
//! back in), or minimized into a title at its dock position. Which panels exist
//! is derived from application state, the RTA is shown whenever any channel has
//! analysis enabled, and plugin windows are opened by their strip, while
//! geometry, placement, minimize state, and stacking order are persisted as the
//! mixer layout.
//!
//! Dragging reuses the full-viewport "catcher" idiom already used by the
//! context and control-group menus: while a drag is in progress a transparent
//! overlay captures `mousemove`/`mouseup`, so no manual event-listener
//! lifecycle is needed.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use api::{ChainHost, PluginId, SessionId};
use musli_web::web03::prelude::*;
use serde::{Deserialize, Serialize};
use web_sys::{HtmlElement, MouseEvent};
use yew::prelude::*;

use crate::components::{Attack, MeterConfig, Plugins, Release, Rta, Settings, SettingsTab};
use crate::error::{Error, ErrorSink, Message};
use crate::l10n::{L10n, args};
use crate::state::Global;

/// Identifies a managed window. Add a variant here (plus its presence rule and
/// content in [`WindowManager::view`]) to host another panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum WindowId {
    /// The realtime analyzer.
    Rta,
    /// The plugin chains of one host.
    Plugins(ChainHost),
    /// Everything about livemix that is a setting rather than a mix.
    Settings,
}

const LAYOUT_KEY: &str = "layout";

/// Where the windows are is the clearest thing a session owns: joining one is
/// meant to put the surface back the way that session left it.
const LAYOUT_SCOPE: api::ConfigScope = api::ConfigScope::Session;

const LAYOUT_VERSION: u32 = 1;

/// Which of the deliberately-opened windows are open, and how to open one.
///
/// The analyzer's presence is derived from state, it is up whenever something
/// is being analyzed, but the settings and plugin windows are opened by a
/// press, so the set has to live somewhere the surface doing the pressing and
/// the window manager can both see. It is owned by the app and handed down as
/// context, which is also what lets a window's own close button reach it.
#[derive(Clone, PartialEq)]
pub(crate) struct OpenWindows {
    open: Rc<BTreeSet<WindowId>>,
    /// Changes only when an open/close action should be persisted.
    revision: u64,
    /// The effect a window was last asked to work on, so a strip can open one
    /// straight onto the effect that was double-clicked rather than onto
    /// whichever the editor would have picked.
    focus: Option<(ChainHost, PluginId)>,
    toggle: Callback<(WindowId, Option<PluginId>)>,
    set: Callback<Rc<BTreeSet<WindowId>>>,
}

impl OpenWindows {
    pub(crate) fn new(
        open: Rc<BTreeSet<WindowId>>,
        revision: u64,
        focus: Option<(ChainHost, PluginId)>,
        toggle: Callback<(WindowId, Option<PluginId>)>,
        set: Callback<Rc<BTreeSet<WindowId>>>,
    ) -> Self {
        Self {
            open,
            revision,
            focus,
            toggle,
            set,
        }
    }

    /// Open a window, or close it if it is already open.
    #[inline]
    fn toggle_window(&self, id: WindowId) {
        self.toggle.emit((id, None));
    }

    /// Open the window for a host, or close it if it is already open.
    #[inline]
    pub(crate) fn toggle(&self, host: ChainHost) {
        self.toggle_window(WindowId::Plugins(host));
    }

    /// Open the window for a host on one particular effect. Never a close: a
    /// press that names what to work on has asked to see it.
    #[inline]
    pub(crate) fn open_at(&self, host: ChainHost, plugin_id: PluginId) {
        self.toggle.emit((WindowId::Plugins(host), Some(plugin_id)));
    }

    /// Show the settings, or put them away if they are already up.
    #[inline]
    pub(crate) fn toggle_settings(&self) {
        self.toggle_window(WindowId::Settings);
    }

    /// The effect this host's window was last asked to work on.
    #[inline]
    fn focus_of(&self, host: ChainHost) -> Option<PluginId> {
        self.focus
            .filter(|(focused, _)| *focused == host)
            .map(|(_, plugin_id)| plugin_id)
    }

    #[inline]
    pub(crate) fn is_open(&self, host: ChainHost) -> bool {
        self.open.contains(&WindowId::Plugins(host))
    }

    #[inline]
    pub(crate) fn is_settings_open(&self) -> bool {
        self.open.contains(&WindowId::Settings)
    }

    /// Make the open windows match a saved layout exactly.
    fn set_open(&self, open: BTreeSet<WindowId>) {
        if *self.open != open {
            self.set.emit(Rc::new(open));
        }
    }

    #[inline]
    fn persistence_revision(&self) -> u64 {
        self.revision
    }

    #[inline]
    fn open_windows(&self) -> &BTreeSet<WindowId> {
        &self.open
    }

    #[inline]
    fn iter(&self) -> impl Iterator<Item = WindowId> + '_ {
        self.open.iter().copied()
    }
}

impl WindowId {
    /// The title shown in the window's titlebar.
    fn title(self, global: &Global, l10n: &L10n) -> String {
        match self {
            WindowId::Rta => l10n.text("window-rta"),
            WindowId::Settings => l10n.text("window-settings"),
            WindowId::Plugins(ChainHost::Port { id }) => {
                let ports = global.ports().borrow();
                let direction = ports.get(&id).map(|p| p.direction.long()).unwrap_or("?");
                let name = ports.get(&id).map(|p| p.name.as_str()).unwrap_or("?");

                l10n.msg(
                    "window-fx-port",
                    &args([("direction", direction), ("name", name)]),
                )
            }
            WindowId::Plugins(ChainHost::Bus { id }) => {
                let buses = global.buses().borrow();
                let name = buses.get(&id).map(|b| b.name.as_str()).unwrap_or("?");

                l10n.msg("window-fx-bus", &args([("name", name)]))
            }
        }
    }
}

/// Per-window view state: where the window currently lives.
#[derive(Debug, Clone, Copy, PartialEq)]
struct WinUi {
    /// Whether the window is popped out into a floating box (vs docked).
    floating: bool,
    /// The floating box's top-left in viewport pixels. Only meaningful while
    /// `floating`; seeded from the docked rect on pop-out.
    x: f64,
    y: f64,
    /// Floating dimensions are application state rather than native CSS resize
    /// state, so moving or rerendering a window cannot reset them.
    width: f64,
    height: f64,
    /// Whether only this window's title is shown in the dock.
    minimized: bool,
    /// Position among windows in the dock, including minimized titles. This is
    /// independent of `z`, which only controls overlapping floating windows.
    dock_order: u32,
    /// Relative stacking order. Larger values are in front.
    z: u32,
}

impl Default for WinUi {
    fn default() -> Self {
        Self {
            floating: false,
            x: 96.0,
            y: 96.0,
            width: 672.0,
            height: 608.0,
            minimized: false,
            dock_order: 0,
            z: 0,
        }
    }
}

/// JSON envelope stored under the database's `layout` config key.
#[derive(Debug, Serialize, Deserialize)]
struct StoredLayout {
    version: u32,
    #[serde(default)]
    rta_attack: Attack,
    #[serde(default)]
    rta_release: Release,
    /// Explicit dock width after the user has resized it. Older layouts retain
    /// the content-sized dock by leaving this absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dock_width: Option<f64>,
    /// The settings page on show. Here rather than in the settings window
    /// itself because a session is meant to put the surface back exactly as it
    /// was left, and because two clients in one session should be reading the
    /// same page as each other.
    #[serde(default)]
    settings_tab: SettingsTab,
    windows: Vec<StoredWindow>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum StoredWindowKind {
    Rta,
    PortPlugins,
    BusPlugins,
    Settings,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredWindow {
    kind: StoredWindowKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    /// Whether a window that is opened by a press is open. The RTA's presence
    /// remains derived from whether any mixer strip has analysis enabled, so it
    /// is the one window this says nothing about.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    open: bool,
    floating: bool,
    minimized: bool,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    #[serde(default)]
    dock_order: u32,
    z: u32,
}

impl StoredWindow {
    fn from_ui(id: WindowId, ui: WinUi, open: bool) -> Self {
        let (kind, id) = match id {
            WindowId::Rta => (StoredWindowKind::Rta, None),
            WindowId::Settings => (StoredWindowKind::Settings, None),
            WindowId::Plugins(ChainHost::Port { id }) => {
                (StoredWindowKind::PortPlugins, Some(id.to_string()))
            }
            WindowId::Plugins(ChainHost::Bus { id }) => {
                (StoredWindowKind::BusPlugins, Some(id.to_string()))
            }
        };

        Self {
            kind,
            id,
            open,
            floating: ui.floating,
            minimized: ui.minimized,
            x: ui.x,
            y: ui.y,
            width: ui.width,
            height: ui.height,
            dock_order: ui.dock_order,
            z: ui.z,
        }
    }

    fn into_ui(self) -> Option<(WindowId, WinUi, bool)> {
        let open = self.open;
        let id = match self.kind {
            StoredWindowKind::Rta => WindowId::Rta,
            StoredWindowKind::Settings => WindowId::Settings,
            StoredWindowKind::PortPlugins => {
                let id = self.id?.parse().ok()?;
                WindowId::Plugins(ChainHost::Port { id })
            }
            StoredWindowKind::BusPlugins => {
                let id = self.id?.parse().ok()?;
                WindowId::Plugins(ChainHost::Bus { id })
            }
        };

        let (viewport_width, viewport_height) = viewport_size();
        let width = finite_or(self.width, WinUi::default().width)
            .max(MIN_FLOATING_WIDTH)
            .min(viewport_width.max(1.0));
        let height = finite_or(self.height, WinUi::default().height)
            .max(MIN_FLOATING_HEIGHT)
            .min(viewport_height.max(1.0));

        Some((
            id,
            WinUi {
                floating: self.floating,
                minimized: self.minimized,
                x: finite_or(self.x, 0.0).clamp(0.0, (viewport_width - width).max(0.0)),
                y: finite_or(self.y, 0.0).clamp(0.0, (viewport_height - height).max(0.0)),
                width,
                height,
                dock_order: self.dock_order,
                z: self.z,
            },
            open,
        ))
    }
}

/// A layout as it is applied. Its default is the surface as it ships, which is
/// what a session that has never been arranged is showing.
#[derive(Debug, Default, PartialEq)]
struct DecodedLayout {
    windows: HashMap<WindowId, WinUi>,
    open: BTreeSet<WindowId>,
    rta_attack: Attack,
    rta_release: Release,
    dock_width: Option<f64>,
    settings_tab: SettingsTab,
}

/// An in-progress titlebar drag.
#[derive(Debug, Clone, Copy)]
struct Drag {
    id: WindowId,
    /// Pointer offset from the window's top-left when the drag began, so the
    /// window tracks the cursor without jumping.
    dx: f64,
    dy: f64,
    /// Pointer-down position, used to distinguish a click from a drag.
    start_x: f64,
    start_y: f64,
    /// A docked titlebar only pops out once the pointer actually moves.
    undock: bool,
}

/// The edge or corner being used to resize a floating window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResizeEdges {
    left: bool,
    right: bool,
    top: bool,
    bottom: bool,
}

impl ResizeEdges {
    const ALL: [(&'static str, Self); 8] = [
        ("north", Self::new(false, false, true, false)),
        ("south", Self::new(false, false, false, true)),
        ("west", Self::new(true, false, false, false)),
        ("east", Self::new(false, true, false, false)),
        ("north-west", Self::new(true, false, true, false)),
        ("north-east", Self::new(false, true, true, false)),
        ("south-west", Self::new(true, false, false, true)),
        ("south-east", Self::new(false, true, false, true)),
    ];

    const fn new(left: bool, right: bool, top: bool, bottom: bool) -> Self {
        Self {
            left,
            right,
            top,
            bottom,
        }
    }
}

/// An in-progress resize, measured from the geometry at pointer-down.
#[derive(Debug, Clone, Copy)]
struct Resize {
    id: WindowId,
    edges: ResizeEdges,
    start_x: f64,
    start_y: f64,
    start_ui: WinUi,
}

/// An in-progress drag of the dock's left edge.
#[derive(Debug, Clone, Copy)]
struct DockResize {
    start_x: f64,
    start_width: f64,
}

const MIN_FLOATING_WIDTH: f64 = 352.0;
const MIN_FLOATING_HEIGHT: f64 = 192.0;
const MIN_DOCK_WIDTH: f64 = 320.0;
const MIN_MAIN_WIDTH: f64 = 240.0;
const DRAG_THRESHOLD: f64 = 3.0;

#[inline]
fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value } else { fallback }
}

/// Resize from the dock's left edge, leaving useful mixer space whenever the
/// viewport is wide enough to hold both minimums.
fn resized_dock(start_width: f64, dx: f64, viewport_width: f64) -> f64 {
    let maximum = (viewport_width - MIN_MAIN_WIDTH)
        .max(1.0)
        .min(viewport_width.max(1.0));
    let minimum = MIN_DOCK_WIDTH.min(maximum);
    (start_width - dx).clamp(minimum, maximum)
}

#[cfg(target_arch = "wasm32")]
fn viewport_size() -> (f64, f64) {
    let Some(window) = web_sys::window() else {
        return (1920.0, 1080.0);
    };

    let width = window
        .inner_width()
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(1920.0);
    let height = window
        .inner_height()
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(1080.0);
    (width, height)
}

#[cfg(not(target_arch = "wasm32"))]
fn viewport_size() -> (f64, f64) {
    (1920.0, 1080.0)
}

fn decode_layout(payload: &str) -> Option<DecodedLayout> {
    let layout: StoredLayout = serde_json::from_str(payload).ok()?;

    if layout.version != LAYOUT_VERSION {
        return None;
    }

    let mut windows = HashMap::new();
    let mut open = BTreeSet::new();

    for (id, ui, is_open) in layout.windows.into_iter().filter_map(StoredWindow::into_ui) {
        if is_open {
            open.insert(id);
        }

        windows.insert(id, ui);
    }

    let viewport_width = viewport_size().0;
    let dock_width = layout
        .dock_width
        .filter(|width| width.is_finite())
        .map(|width| resized_dock(width, 0.0, viewport_width));

    Some(DecodedLayout {
        windows,
        open,
        rta_attack: layout.rta_attack,
        rta_release: layout.rta_release,
        dock_width,
        settings_tab: layout.settings_tab,
    })
}

fn encode_layout(
    windows: &HashMap<WindowId, WinUi>,
    open: &BTreeSet<WindowId>,
    rta_attack: Attack,
    rta_release: Release,
    dock_width: Option<f64>,
    settings_tab: SettingsTab,
) -> Result<String, serde_json::Error> {
    let mut entries = windows
        .iter()
        .map(|(&id, &ui)| (id, ui))
        .collect::<Vec<_>>();

    // A newly opened window may not have geometry yet. Include it with the
    // default docked geometry so one press of FX or Settings is enough to save
    // it.
    entries.extend(
        open.iter()
            .copied()
            .filter(|id| !windows.contains_key(id))
            .map(|id| (id, WinUi::default())),
    );
    entries.sort_by_key(|(id, _)| *id);

    serde_json::to_string(&StoredLayout {
        version: LAYOUT_VERSION,
        rta_attack,
        rta_release,
        dock_width,
        settings_tab,
        windows: entries
            .into_iter()
            .map(|(id, ui)| {
                // The analyzer is the one window whose presence is derived, so
                // it is never recorded as open however it was last left.
                let is_open = id != WindowId::Rta && open.contains(&id);
                StoredWindow::from_ui(id, ui, is_open)
            })
            .collect(),
    })
}

/// Put `id` after every known window and compact existing z values so repeated
/// clicks cannot grow the CSS z-index without bound.
fn bring_to_front(windows: &mut HashMap<WindowId, WinUi>, id: WindowId) -> bool {
    let before = windows.clone();
    let selected = windows.remove(&id).unwrap_or_default();
    let mut ordered = windows
        .iter()
        .map(|(&window_id, ui)| (window_id, ui.z))
        .collect::<Vec<_>>();
    ordered.sort_by_key(|(window_id, z)| (*z, *window_id));

    for (z, (window_id, _)) in ordered.into_iter().enumerate() {
        if let Some(ui) = windows.get_mut(&window_id) {
            ui.z = z as u32;
        }
    }

    windows.insert(
        id,
        WinUi {
            z: windows.len() as u32,
            ..selected
        },
    );

    *windows != before
}

/// Keep DOM order independent of stacking order. Docked windows do not overlap,
/// so moving a focused one in the DOM would put a different panel under the
/// pointer mid-click. Their explicit dock order changes only after a drop,
/// while floating windows use their inline `z-index`.
fn sort_for_render(windows: &mut [(WindowId, WinUi)]) {
    windows.sort_by_key(|(id, ui)| (ui.dock_order, *id));
}

/// Put `id` at `index` and compact the order of every window represented in the
/// dock. `docked` must contain the other dock residents in their current order.
fn order_in_dock(
    windows: &mut HashMap<WindowId, WinUi>,
    mut docked: Vec<WindowId>,
    id: WindowId,
    index: usize,
) {
    docked.retain(|window_id| *window_id != id);
    let index = index.min(docked.len());
    docked.insert(index, id);

    for (dock_order, window_id) in docked.into_iter().enumerate() {
        let ui = windows.entry(window_id).or_default();
        ui.dock_order = dock_order as u32;
    }
}

/// Dock `id` at `index` and expand it there.
fn dock_window_at(
    windows: &mut HashMap<WindowId, WinUi>,
    docked: Vec<WindowId>,
    id: WindowId,
    index: usize,
) {
    order_in_dock(windows, docked, id, index);
    let ui = windows.entry(id).or_default();
    ui.floating = false;
    ui.minimized = false;
}

/// Select an insertion position from the vertical midpoints of the docked
/// windows, which makes the top and bottom half of each panel target the gap on
/// that side.
fn dock_insertion_index(pointer_y: f64, midpoints: &[f64]) -> usize {
    midpoints
        .iter()
        .position(|midpoint| pointer_y < *midpoint)
        .unwrap_or(midpoints.len())
}

fn resized(start: WinUi, edges: ResizeEdges, dx: f64, dy: f64, viewport: (f64, f64)) -> WinUi {
    let mut ui = start;
    let (viewport_width, viewport_height) = viewport;

    if edges.left {
        let right = start.x + start.width;
        ui.x = (start.x + dx).clamp(0.0, (right - MIN_FLOATING_WIDTH).max(0.0));
        ui.width = right - ui.x;
    } else if edges.right {
        let available = (viewport_width - start.x).max(1.0);
        ui.width = (start.width + dx).clamp(MIN_FLOATING_WIDTH.min(available), available);
    }

    if edges.top {
        let bottom = start.y + start.height;
        ui.y = (start.y + dy).clamp(0.0, (bottom - MIN_FLOATING_HEIGHT).max(0.0));
        ui.height = bottom - ui.y;
    } else if edges.bottom {
        let available = (viewport_height - start.y).max(1.0);
        ui.height = (start.height + dy).clamp(MIN_FLOATING_HEIGHT.min(available), available);
    }

    ui
}

pub(crate) enum Msg {
    SetL10n(L10n),
    SetWs(ws::Handle),
    SetGlobal(Global),
    SetOpenWindows(OpenWindows),
    /// Persist which settings page is on show, so that everyone in the session
    /// is looking at the one that was picked.
    SetSettingsTab(SettingsTab),
    /// Toggle a window between docked and floating.
    ToggleFloat(WindowId),
    /// Put a window above the other floating windows.
    Focus(WindowId),
    /// Collapse a window into a title at its position in the dock.
    Minimize(WindowId),
    /// Expand a window from its title in the dock.
    Restore(WindowId),
    /// Persist the main analyzer's rising-bar speed.
    SetRtaAttack(Attack),
    /// Persist the main analyzer's falling-bar speed.
    SetRtaRelease(Release),
    /// Begin dragging a window from its titlebar. Docked windows pop out first.
    DragStart(WindowId, MouseEvent),
    /// Update the dragged window's position.
    DragMove(MouseEvent),
    /// Finish the current drag. `true` allows dropping into the active dock
    /// position; leaving the viewport passes `false`.
    DragEnd(bool),
    /// Begin resizing a floating window from an edge or corner.
    ResizeStart(WindowId, ResizeEdges, MouseEvent),
    /// Update the active resize.
    ResizeMove(MouseEvent),
    /// Finish the active resize.
    ResizeEnd,
    /// Begin resizing the dock from its left edge.
    DockResizeStart(MouseEvent),
    /// Update the dock width during an edge drag.
    DockResizeMove(MouseEvent),
    /// Finish resizing the dock and persist its width.
    DockResizeEnd,
    /// Close a window. For the RTA this disables analysis on every target,
    /// which is what makes the (auto-shown) window go away.
    Close(WindowId),
    WebSocketError(ws::Error),
    /// Reply to an RTA close request.
    CloseResponse(Result<ws::RawPacket, ws::Error>),
    /// Reply to a persisted layout update.
    LayoutResponse(Result<ws::RawPacket, ws::Error>),
}

impl From<ws::Error> for Msg {
    #[inline]
    fn from(err: ws::Error) -> Self {
        Msg::WebSocketError(err)
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// The stored settings the settings window edits. Passed through rather
    /// than read here, because the app is where stored settings are decoded and
    /// this is only the frame the window sits in.
    pub(crate) meters: MeterConfig,
    pub(crate) graph: api::GraphConfig,
    /// The session being looked through. Moving to another one is the only
    /// thing that puts the surface back to what it ships as, which is why the
    /// window manager is told which it is rather than inferring it from a layout
    /// going missing.
    pub(crate) session: SessionId,
    /// Whether the server has finished stating everything. Watched here because
    /// a reconnect re-announces the layout that is already up, and the surface
    /// has to be willing to hear it again.
    pub(crate) ready: bool,
    #[prop_or_default]
    pub(crate) onwebsocketerror: Callback<ws::Error>,
}

pub(crate) struct WindowManager {
    ws: ws::Handle,
    _ws_handle: ContextHandle<ws::Handle>,
    global: Global,
    _global_handle: ContextHandle<Global>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    errors: ErrorSink,
    _errors_handle: ContextHandle<ErrorSink>,
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    /// Which settings page is on show, stored in the layout so that it is the
    /// session's choice rather than this browser's.
    settings_tab: SettingsTab,
    /// Placement state per window, created lazily on first interaction.
    windows: HashMap<WindowId, WinUi>,
    /// DOM roots used to seed a docked window's floating geometry.
    window_refs: RefCell<HashMap<WindowId, NodeRef>>,
    /// The dock DOM root, used to hit-test title drags.
    dock_ref: NodeRef,
    /// User-selected dock width. `None` retains the original content-sized
    /// behavior until the resize handle is used.
    dock_width: Option<f64>,
    /// Last layout payload loaded or sent, to avoid replaying our own update.
    layout_payload: Option<String>,
    /// Whether that payload is one written here that has not been seen coming
    /// back yet. While it has not, the session still holds the layout it is
    /// about to replace, and that is not something to follow.
    layout_written: bool,
    /// The current titlebar drag, if any.
    drag: Option<Drag>,
    /// Insertion position offered by the dock during the current drag.
    dock_target: Option<usize>,
    /// Display ballistics shared with the main RTA and stored in the layout.
    rta_attack: Attack,
    rta_release: Release,
    /// Whether the analyzer panel is on show. It opens when something starts
    /// being analyzed and stays open until it is closed, so dropping its last
    /// source leaves the panel standing, with its own list of sources, which is
    /// where a source is added back from, rather than making it disappear.
    rta_open: bool,
    /// What [`Self::rta_active`] last reported, so the panel opens on the edge
    /// rather than on the level: closing it must not be undone by whatever
    /// update arrives next while its sources are still being turned off.
    rta_was_active: bool,
    /// The current edge/corner resize, if any.
    resize: Option<Resize>,
    /// The current dock-width resize, if any.
    dock_resize: Option<DockResize>,
    /// Retains the in-flight "disable analysis" requests issued on close so
    /// they are not cancelled before the server replies.
    close_reqs: Vec<ws::Request>,
    /// Retains the latest in-flight layout request.
    layout_req: ws::Request,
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

    /// The placement for a window, or the default (docked) if untouched.
    fn ui(&self, id: WindowId) -> WinUi {
        self.windows.get(&id).copied().unwrap_or_default()
    }

    fn window_ref(&self, id: WindowId) -> NodeRef {
        self.window_refs.borrow_mut().entry(id).or_default().clone()
    }

    /// Every window currently represented by application state, in stable dock
    /// order. Floating windows retain that order for when they are docked
    /// again.
    fn present_windows(&self) -> Vec<(WindowId, WinUi)> {
        let present = self
            .rta_open
            .then_some(WindowId::Rta)
            .into_iter()
            .chain(self.open_windows.iter());

        let mut present = present.map(|id| (id, self.ui(id))).collect::<Vec<_>>();
        sort_for_render(&mut present);
        present
    }

    /// Windows currently represented in the dock, optionally omitting the
    /// window being dragged. A minimized floating window lives here until it is
    /// restored to its saved floating geometry.
    fn docked_window_ids(&self, exclude: Option<WindowId>) -> Vec<WindowId> {
        self.present_windows()
            .into_iter()
            .filter_map(|(id, ui)| {
                ((!ui.floating || ui.minimized) && Some(id) != exclude).then_some(id)
            })
            .collect()
    }

    /// Return the dock insertion position under the viewport point, if any.
    fn dock_target_at(&self, dragged: WindowId, x: f64, y: f64) -> Option<usize> {
        let dock = self.dock_ref.cast::<HtmlElement>()?;
        let rect = dock.get_bounding_client_rect();

        if x < rect.left() || x > rect.right() || y < rect.top() || y > rect.bottom() {
            return None;
        }

        let midpoints = self
            .docked_window_ids(Some(dragged))
            .into_iter()
            .filter_map(|id| {
                self.window_ref(id).cast::<HtmlElement>().map(|window| {
                    let rect = window.get_bounding_client_rect();
                    rect.top() + rect.height() / 2.0
                })
            })
            .collect::<Vec<_>>();

        Some(dock_insertion_index(y, &midpoints))
    }

    /// Seed a docked window's floating top-left from its current DOM box.
    fn undock_geometry(&self, id: WindowId, mut ui: WinUi, keep_size: bool) -> WinUi {
        if let Some(el) = self.window_ref(id).cast::<HtmlElement>() {
            let rect = el.get_bounding_client_rect();
            ui.x = rect.left();
            ui.y = rect.top();

            if !keep_size {
                ui.width = rect.width().max(MIN_FLOATING_WIDTH);
                ui.height = rect.height().max(MIN_FLOATING_HEIGHT);
            }
        }

        ui.floating = true;
        ui
    }

    /// Give a previously untouched docked window real geometry before another
    /// interaction (focus or minimize) makes it a persisted entry.
    fn remember_docked_geometry(&mut self, id: WindowId) -> bool {
        if self.windows.contains_key(&id) {
            return false;
        }

        let mut ui = self.undock_geometry(id, WinUi::default(), false);
        ui.floating = false;
        self.windows.insert(id, ui);
        true
    }

    fn apply_layout(&mut self, layout: DecodedLayout) {
        self.windows = layout.windows;
        self.rta_attack = layout.rta_attack;
        self.rta_release = layout.rta_release;
        self.dock_width = layout.dock_width;
        self.settings_tab = layout.settings_tab;
        self.open_windows.set_open(layout.open);
    }

    fn load_layout(&mut self) {
        let payload = self
            .global
            .session_configs()
            .borrow()
            .get(LAYOUT_KEY)
            .cloned();

        // Nothing here is the surface being told nothing, not being told to put
        // itself away. Everything a session is showing is dropped on a reconnect
        // and re-announced behind it, and a session that has never been arranged
        // has no layout to announce at all, so an absence is never an answer:
        // acting on one closes whatever is open on no evidence. What it does
        // mean is that the last payload no longer stands, so an identical one
        // arriving next is applied rather than mistaken for our own update.
        // Putting the surface back to what it ships as is a session change, and
        // `changed` is where that is seen.
        let Some(payload) = payload else {
            self.layout_payload = None;
            self.layout_written = false;
            return;
        };

        // Our own update, come back. The session holds it now, so there is
        // nothing outstanding and nothing to apply: this is already the surface.
        if self.layout_payload.as_deref() == Some(payload.as_str()) {
            self.layout_written = false;
            return;
        }

        // This runs on every state event, not only on a layout change, so it is
        // reached constantly in the moment between writing a layout and hearing
        // it back. What is here until then is the layout the write is replacing:
        // applying it would undo the press that caused the write, and a window
        // just opened would close again on whatever update arrived next.
        if self.layout_written {
            return;
        }

        if let Some(layout) = decode_layout(&payload) {
            self.apply_layout(layout);
        }

        self.layout_payload = Some(payload);
    }

    fn persist_layout(&mut self, ctx: &Context<Self>) {
        let payload = match encode_layout(
            &self.windows,
            self.open_windows.open_windows(),
            self.rta_attack,
            self.rta_release,
            self.dock_width,
            self.settings_tab,
        ) {
            Ok(payload) => payload,
            Err(error) => {
                self.errors.emit(Error::new(Message::SavingLayout, error));
                return;
            }
        };

        self.layout_payload = Some(payload.clone());
        self.layout_written = true;
        self.layout_req = self
            .ws
            .request()
            .body(api::SetConfigRequest {
                key: LAYOUT_KEY.to_owned(),
                payload,
                scope: LAYOUT_SCOPE,
            })
            .on_raw_packet(ctx.link().callback(Msg::LayoutResponse))
            .send();
    }

    /// Render one window (docked or floating) with its chrome and body.
    fn render_window(&self, ctx: &Context<Self>, id: WindowId, ui: WinUi) -> Html {
        let link = ctx.link();

        let on_toggle_float = link.callback(move |_| Msg::ToggleFloat(id));
        let on_focus = link.callback(move |_: MouseEvent| Msg::Focus(id));
        let on_minimize = link.callback(move |_| Msg::Minimize(id));
        let on_close = link.callback(move |_| Msg::Close(id));
        let on_drag_start = link.callback(move |e: MouseEvent| Msg::DragStart(id, e));

        let body = match id {
            WindowId::Rta => html! {
                <Rta
                    attack={Some(self.rta_attack)}
                    release={Some(self.rta_release)}
                    onattack={link.callback(Msg::SetRtaAttack)}
                    onrelease={link.callback(Msg::SetRtaRelease)}
                />
            },
            WindowId::Settings => html! {
                <Settings
                    tab={self.settings_tab}
                    meters={ctx.props().meters}
                    graph={ctx.props().graph}
                    ontab={link.callback(Msg::SetSettingsTab)}
                />
            },
            WindowId::Plugins(host) => {
                let focus = self.open_windows.focus_of(host);
                html! { <Plugins {host} {focus} /> }
            }
        };

        let resize_handles = ui.floating.then(|| {
            ResizeEdges::ALL
                .into_iter()
                .map(|(edge, edges)| {
                    let onmousedown =
                        link.callback(move |e: MouseEvent| Msg::ResizeStart(id, edges, e));

                    html! {
                        <div
                            class={classes!("window-resize-handle", format!("window-resize-{edge}"))}
                            {onmousedown}
                        />
                    }
                })
                .collect::<Html>()
        });

        let dragging = self.drag.is_some_and(|drag| drag.id == id) && ui.floating;
        let (class, style, node_ref) = if ui.floating {
            (
                classes!(
                    "window",
                    "window-floating",
                    dragging.then_some("window-dragging"),
                ),
                Some(format!(
                    "left: {}px; top: {}px; width: {}px; height: {}px; z-index: {};",
                    ui.x,
                    ui.y,
                    ui.width,
                    ui.height,
                    600 + ui.z.min(399)
                )),
                self.window_ref(id),
            )
        } else {
            (classes!("window"), None, self.window_ref(id))
        };

        let toggle_icon = if ui.floating {
            "icon arrow-down-left"
        } else {
            "icon arrow-up-right"
        };
        let toggle_title = self.l10n.text(if ui.floating {
            "window-dock"
        } else {
            "window-float"
        });

        html! {
            <div {class} style={style} ref={node_ref} onmousedown={on_focus}>
                <div class="window-title" onmousedown={on_drag_start}>
                    <span class="window-title-text">{id.title(&self.global, &self.l10n)}</span>
                    <span
                        class="window-actions"
                        onmousedown={Callback::from(|e: MouseEvent| e.stop_propagation())}
                    >
                        <span
                            class="window-btn"
                            title={toggle_title}
                            onclick={on_toggle_float}
                        ><span class={toggle_icon} /></span>
                        <span class="window-btn" title={self.l10n.text("window-minimize")} onclick={on_minimize}>
                            <span class="icon minus" />
                        </span>
                        <span class="window-btn" title={self.l10n.text("window-close")} onclick={on_close}>
                            <span class="icon x-mark" />
                        </span>
                    </span>
                </div>
                <div class="window-body">{body}</div>
                {resize_handles}
            </div>
        }
    }

    /// Render a minimized window as one title in the dock.
    fn render_minimized(&self, ctx: &Context<Self>, id: WindowId) -> Html {
        let on_restore = ctx.link().callback(move |_| Msg::Restore(id));
        let on_close = ctx.link().callback(move |_| Msg::Close(id));

        html! {
            <div class="window window-minimized" ref={self.window_ref(id)}>
                <div class="window-title" onclick={on_restore} title={self.l10n.text("window-expand")}>
                    <span class="window-title-text">{id.title(&self.global, &self.l10n)}</span>
                    <span
                        class="window-actions"
                        onclick={Callback::from(|e: MouseEvent| e.stop_propagation())}
                    >
                        <span class="window-btn" title={self.l10n.text("window-expand")} onclick={
                            ctx.link().callback(move |_| Msg::Restore(id))
                        }>
                            <span class="icon plus" />
                        </span>
                        <span class="window-btn" title={self.l10n.text("window-close")} onclick={on_close}>
                            <span class="icon x-mark" />
                        </span>
                    </span>
                </div>
            </div>
        }
    }

    /// Disable analysis on every currently-analyzed target.
    fn close_rta(&mut self, ctx: &Context<Self>) {
        self.close_reqs.clear();

        // Snapshot the ids first so the borrows are released before we send.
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
            let request = self
                .ws
                .request()
                .body(api::SetPortAnalyzeRequest {
                    port_id,
                    analyze: false,
                })
                .on_raw_packet(ctx.link().callback(Msg::CloseResponse))
                .send();
            self.close_reqs.push(request);
        }

        for bus_id in bus_ids {
            let request = self
                .ws
                .request()
                .body(api::SetBusAnalyzeRequest {
                    bus_id,
                    analyze: false,
                })
                .on_raw_packet(ctx.link().callback(Msg::CloseResponse))
                .send();
            self.close_reqs.push(request);
        }

        for (bus_id, from_port) in bus_input_ids {
            let request = self
                .ws
                .request()
                .body(api::SetBusInputAnalyzeRequest {
                    bus_id,
                    from_port,
                    analyze: false,
                })
                .on_raw_packet(ctx.link().callback(Msg::CloseResponse))
                .send();
            self.close_reqs.push(request);
        }
    }
}

impl Component for WindowManager {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (ws, _ws_handle) = ctx
            .link()
            .context::<ws::Handle>(ctx.link().callback(Msg::SetWs))
            .expect("missing ws handle");

        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(ctx.link().callback(Msg::SetGlobal))
            .expect("missing global");

        let (l10n, _l10n_handle) = ctx
            .link()
            .context::<L10n>(ctx.link().callback(Msg::SetL10n))
            .expect("missing l10n");

        let (errors, _errors_handle) = ctx
            .link()
            .context::<ErrorSink>(Callback::noop())
            .expect("missing error sink");

        let (open_windows, _open_windows_handle) = ctx
            .link()
            .context::<OpenWindows>(ctx.link().callback(Msg::SetOpenWindows))
            .expect("missing open windows");

        let mut manager = Self {
            ws,
            _ws_handle,
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            errors,
            _errors_handle,
            open_windows,
            _open_windows_handle,
            settings_tab: SettingsTab::default(),
            windows: HashMap::new(),
            window_refs: RefCell::new(HashMap::new()),
            dock_ref: NodeRef::default(),
            dock_width: None,
            layout_payload: None,
            layout_written: false,
            drag: None,
            dock_target: None,
            rta_attack: Attack::default(),
            rta_release: Release::default(),
            rta_open: false,
            rta_was_active: false,
            resize: None,
            dock_resize: None,
            close_reqs: Vec::new(),
            layout_req: ws::Request::default(),
        };
        manager.load_layout();
        manager
    }

    /// The two moments the surface is put back rather than merely kept up to
    /// date. Both are told to this component rather than worked out from the
    /// layout going missing, because a layout is missing for a third reason as
    /// well: it has been written and its update has not come back yet.
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        // A dropped connection puts the windows away, since the graph they point
        // at is restated from scratch, and the layout announced on the way back
        // is what puts them up again. That layout is usually the one already
        // applied, so the payload remembered to keep this from replaying its own
        // writes has to go with the connection: held onto, it reads the
        // re-announcement as an echo and leaves the surface empty.
        if !ctx.props().ready {
            self.layout_payload = None;
            self.layout_written = false;
            return true;
        }

        // A session that has never been arranged announces no layout at all, so
        // nothing would arrive to replace what the last one was showing. Joining
        // is therefore what puts the surface back to what it ships as, and
        // whatever layout that session does have lands on top of it a moment
        // later.
        if ctx.props().session != old.session {
            self.apply_layout(DecodedLayout::default());
            self.layout_payload = None;
            self.layout_written = false;
        }

        self.load_layout();
        true
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetWs(ws) => {
                self.ws = ws;
                false
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::SetGlobal(global) => {
                self.global = global;

                // Something starting to be analyzed brings the panel up. It is
                // the transition that opens it, not the state: the panel is
                // closed by turning its sources off, and the updates carrying
                // that away must not open it again on the way past.
                let active = self.rta_active();

                if active && !self.rta_was_active {
                    self.rta_open = true;
                }

                self.rta_was_active = active;

                self.load_layout();
                true
            }
            Msg::SetOpenWindows(open_windows) => {
                let should_persist =
                    self.open_windows.persistence_revision() != open_windows.persistence_revision();
                let new_windows = open_windows
                    .open_windows()
                    .difference(self.open_windows.open_windows())
                    .copied()
                    .filter(|id| !self.windows.contains_key(id))
                    .collect::<Vec<_>>();
                self.open_windows = open_windows;

                if should_persist {
                    for id in new_windows {
                        let docked = self.docked_window_ids(Some(id));
                        let index = docked.len();
                        dock_window_at(&mut self.windows, docked, id, index);
                    }

                    self.persist_layout(ctx);
                }

                true
            }
            Msg::SetSettingsTab(tab) => {
                if self.settings_tab == tab {
                    return false;
                }

                self.settings_tab = tab;
                self.persist_layout(ctx);
                true
            }
            Msg::ToggleFloat(id) => {
                let known = self.windows.contains_key(&id);
                let mut ui = self.ui(id);

                if !ui.floating {
                    // Popping out starts in the docked box's current position.
                    // Once a window has its own size, later dock/pop-out cycles
                    // retain it.
                    ui = self.undock_geometry(id, ui, known);
                    self.windows.insert(id, ui);
                } else {
                    // The dock button has no pointer position to target, so put
                    // the window after the existing expanded docked windows.
                    let docked = self.docked_window_ids(Some(id));
                    let index = docked.len();
                    dock_window_at(&mut self.windows, docked, id, index);
                }

                bring_to_front(&mut self.windows, id);
                self.persist_layout(ctx);
                true
            }
            Msg::Focus(id) => {
                let remembered = self.remember_docked_geometry(id);
                let changed = bring_to_front(&mut self.windows, id) || remembered;
                if changed {
                    self.persist_layout(ctx);
                }
                changed
            }
            Msg::Minimize(id) => {
                self.remember_docked_geometry(id);
                let mut ui = self.ui(id);

                // A floating window has no current dock position. Put its
                // minimized title after the existing dock residents, while
                // retaining its floating geometry for restoration.
                if ui.floating {
                    let docked = self.docked_window_ids(Some(id));
                    let index = docked.len();
                    order_in_dock(&mut self.windows, docked, id, index);
                    ui = self.ui(id);
                }

                ui.minimized = true;
                self.windows.insert(id, ui);
                bring_to_front(&mut self.windows, id);
                self.persist_layout(ctx);
                true
            }
            Msg::Restore(id) => {
                let mut ui = self.ui(id);
                ui.minimized = false;
                self.windows.insert(id, ui);
                bring_to_front(&mut self.windows, id);
                self.persist_layout(ctx);
                true
            }
            Msg::SetRtaAttack(attack) => {
                if self.rta_attack == attack {
                    return false;
                }

                self.rta_attack = attack;
                self.persist_layout(ctx);
                true
            }
            Msg::SetRtaRelease(release) => {
                if self.rta_release == release {
                    return false;
                }

                self.rta_release = release;
                self.persist_layout(ctx);
                true
            }
            Msg::DragStart(id, e) => {
                self.remember_docked_geometry(id);
                let ui = self.ui(id);

                e.prevent_default();
                self.resize = None;
                self.dock_resize = None;
                self.dock_target = None;
                bring_to_front(&mut self.windows, id);

                let (origin_x, origin_y) = if ui.floating {
                    (ui.x, ui.y)
                } else {
                    self.window_ref(id)
                        .cast::<HtmlElement>()
                        .map(|el| {
                            let rect = el.get_bounding_client_rect();
                            (rect.left(), rect.top())
                        })
                        .unwrap_or((ui.x, ui.y))
                };

                self.drag = Some(Drag {
                    id,
                    dx: e.client_x() as f64 - origin_x,
                    dy: e.client_y() as f64 - origin_y,
                    start_x: e.client_x() as f64,
                    start_y: e.client_y() as f64,
                    undock: !ui.floating,
                });

                true
            }
            Msg::DragMove(e) => {
                let Some(drag) = self.drag else {
                    return false;
                };

                let mut ui = self.ui(drag.id);

                if drag.undock && !ui.floating {
                    let moved_x = (e.client_x() as f64 - drag.start_x).abs();
                    let moved_y = (e.client_y() as f64 - drag.start_y).abs();

                    if moved_x < DRAG_THRESHOLD && moved_y < DRAG_THRESHOLD {
                        return false;
                    }

                    ui = self.undock_geometry(drag.id, ui, true);
                }

                let (viewport_width, viewport_height) = viewport_size();
                ui.x = (e.client_x() as f64 - drag.dx)
                    .clamp(0.0, (viewport_width - ui.width).max(0.0));
                ui.y = (e.client_y() as f64 - drag.dy)
                    .clamp(0.0, (viewport_height - ui.height).max(0.0));
                self.windows.insert(drag.id, ui);

                self.dock_target = if ui.floating {
                    self.dock_target_at(drag.id, e.client_x() as f64, e.client_y() as f64)
                } else {
                    None
                };
                true
            }
            Msg::DragEnd(allow_dock) => {
                let drag = self.drag.take();
                let dock_target = self.dock_target.take();

                if let Some(drag) = drag {
                    if allow_dock && let Some(index) = dock_target {
                        let docked = self.docked_window_ids(Some(drag.id));
                        dock_window_at(&mut self.windows, docked, drag.id, index);
                    }

                    self.persist_layout(ctx);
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
                self.dock_resize = None;
                self.dock_target = None;
                bring_to_front(&mut self.windows, id);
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
                let Some(resize) = self.resize else {
                    return false;
                };

                let ui = resized(
                    resize.start_ui,
                    resize.edges,
                    e.client_x() as f64 - resize.start_x,
                    e.client_y() as f64 - resize.start_y,
                    viewport_size(),
                );
                self.windows.insert(resize.id, ui);
                true
            }
            Msg::ResizeEnd => {
                let was = self.resize.take();
                if was.is_some() {
                    self.persist_layout(ctx);
                }
                was.is_some()
            }
            Msg::DockResizeStart(e) => {
                let Some(dock) = self.dock_ref.cast::<HtmlElement>() else {
                    return false;
                };

                e.prevent_default();
                e.stop_propagation();
                self.drag = None;
                self.resize = None;
                self.dock_target = None;
                self.dock_resize = Some(DockResize {
                    start_x: e.client_x() as f64,
                    start_width: dock.get_bounding_client_rect().width(),
                });
                true
            }
            Msg::DockResizeMove(e) => {
                let Some(resize) = self.dock_resize else {
                    return false;
                };

                self.dock_width = Some(resized_dock(
                    resize.start_width,
                    e.client_x() as f64 - resize.start_x,
                    viewport_size().0,
                ));
                true
            }
            Msg::DockResizeEnd => {
                let was = self.dock_resize.take();
                if was.is_some() {
                    self.persist_layout(ctx);
                }
                was.is_some()
            }
            Msg::Close(id) => {
                match id {
                    // Closing the analyzer also stops the analysis: leaving the
                    // sources on would have the backend computing spectra that
                    // nothing is drawing. The panel itself goes now rather than
                    // when the last of those requests comes back.
                    WindowId::Rta => {
                        self.rta_open = false;
                        self.close_rta(ctx);
                    }
                    id => self.open_windows.toggle_window(id),
                }

                true
            }
            Msg::WebSocketError(error) => {
                self.errors.emit(Error::from(error));
                false
            }
            Msg::CloseResponse(response) => {
                match self.decode_empty(response, Message::ClosingRta) {
                    Ok(()) => false,
                    Err(error) => {
                        self.errors.emit(error);
                        false
                    }
                }
            }
            Msg::LayoutResponse(response) => {
                match self.decode_empty(response, Message::SavingLayout) {
                    Ok(()) => false,
                    Err(error) => {
                        // A write that never landed is never coming back, so the
                        // surface stops waiting for it. Otherwise one failed save
                        // leaves it ignoring the session for good.
                        self.layout_written = false;
                        self.errors.emit(error);
                        false
                    }
                }
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        // Determine which windows are present, then split by placement.
        // Minimized titles remain in the dock sequence at their saved order.
        let mut docked = Vec::new();
        let mut floating = Vec::new();

        for (id, ui) in self.present_windows() {
            if ui.minimized {
                docked.push((id, self.render_minimized(ctx, id)));
                continue;
            }

            let ui = self.ui(id);
            let node = self.render_window(ctx, id, ui);

            if ui.floating {
                floating.push(node);
            } else {
                docked.push((id, node));
            }
        }

        let catcher = if self.drag.is_some() {
            Some(html! {
                <div
                    class="window-drag-catcher"
                    onmousemove={ctx.link().callback(Msg::DragMove)}
                    onmouseup={ctx.link().callback(|_| Msg::DragEnd(true))}
                    onmouseleave={ctx.link().callback(|_| Msg::DragEnd(false))}
                />
            })
        } else if let Some(resize) = self.resize {
            let edge = ResizeEdges::ALL
                .iter()
                .find_map(|(name, edges)| (*edges == resize.edges).then_some(*name))
                .unwrap_or("south-east");

            Some(html! {
                <div
                    class={classes!("window-drag-catcher", format!("window-resizing-{edge}"))}
                    onmousemove={ctx.link().callback(Msg::ResizeMove)}
                    onmouseup={ctx.link().callback(|_| Msg::ResizeEnd)}
                    onmouseleave={ctx.link().callback(|_| Msg::ResizeEnd)}
                />
            })
        } else {
            self.dock_resize.map(|_| {
                html! {
                    <div
                        class="window-drag-catcher window-resizing-west"
                        onmousemove={ctx.link().callback(Msg::DockResizeMove)}
                        onmouseup={ctx.link().callback(|_| Msg::DockResizeEnd)}
                        onmouseleave={ctx.link().callback(|_| Msg::DockResizeEnd)}
                    />
                }
            })
        };

        let docked_count = docked.len();
        let mut docked_nodes = Vec::with_capacity(docked_count + 1);
        for (index, (_, node)) in docked.into_iter().enumerate() {
            if self.dock_target == Some(index) {
                docked_nodes.push(html! { <div class="window-dock-drop-slot" /> });
            }
            docked_nodes.push(node);
        }

        if self.dock_target == Some(docked_count) {
            docked_nodes.push(html! { <div class="window-dock-drop-slot" /> });
        }

        let dock_dragging = self.drag.is_some_and(|drag| self.ui(drag.id).floating);
        let dock_style = self.dock_width.map(|width| format!("width: {width}px;"));
        let on_dock_resize = ctx
            .link()
            .callback(|event: MouseEvent| Msg::DockResizeStart(event));

        // Render the dock when it holds any windows; otherwise its grid column
        // collapses and the mixer reclaims the width. A title drag keeps an
        // empty dock available as a drop target.
        let dock = (!docked_nodes.is_empty() || dock_dragging).then(|| {
            html! {
                <div
                    class={classes!(
                        "window-dock",
                        dock_dragging.then_some("window-dock-dragging")
                    )}
                    style={dock_style}
                    ref={self.dock_ref.clone()}
                >
                    <div
                        class="window-dock-resize"
                        title={self.l10n.text("window-resize-dock")}
                        onmousedown={on_dock_resize}
                    />
                    { for docked_nodes }
                </div>
            }
        });

        html! {
            <>
                { dock }
                { for floating }
                { catcher }
            </>
        }
    }
}

impl WindowManager {
    fn decode_empty(
        &self,
        response: Result<ws::RawPacket, ws::Error>,
        message: Message,
    ) -> Result<(), Error> {
        let packet = response.map_err(|error| Error::new(message.clone(), error))?;
        let api::Empty = packet
            .decode()
            .map_err(|error| Error::new(message, error))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashMap};

    use api::{ChainHost, PortId};

    use super::{
        Attack, Release, ResizeEdges, SettingsTab, WinUi, WindowId, bring_to_front, decode_layout,
        dock_insertion_index, dock_window_at, encode_layout, order_in_dock, resized, resized_dock,
        sort_for_render,
    };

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

    #[test]
    fn layout_roundtrips_geometry_placement_minimize_and_order() {
        let host = ChainHost::Port { id: PortId::new(7) };
        let plugin = WindowId::Plugins(host);
        let mut windows = HashMap::new();
        windows.insert(WindowId::Rta, window());
        windows.insert(
            plugin,
            WinUi {
                floating: false,
                minimized: true,
                dock_order: 4,
                z: 8,
                ..window()
            },
        );
        let open = BTreeSet::from([plugin]);

        let payload = encode_layout(
            &windows,
            &open,
            Attack::Slow,
            Release::Fast,
            Some(512.0),
            SettingsTab::Graph,
        )
        .unwrap();
        let decoded = decode_layout(&payload).unwrap();

        assert_eq!(decoded.windows, windows);
        assert_eq!(decoded.open, open);
        assert_eq!(decoded.rta_attack, Attack::Slow);
        assert_eq!(decoded.rta_release, Release::Fast);
        assert_eq!(decoded.dock_width, Some(512.0));
        assert_eq!(decoded.settings_tab, SettingsTab::Graph);
    }

    #[test]
    fn opening_a_window_alone_adds_it_to_the_saved_layout() {
        let host = ChainHost::Port { id: PortId::new(7) };
        let open = BTreeSet::from([WindowId::Plugins(host), WindowId::Settings]);

        let payload = encode_layout(
            &HashMap::new(),
            &open,
            Attack::default(),
            Release::default(),
            None,
            SettingsTab::default(),
        )
        .unwrap();
        let decoded = decode_layout(&payload).unwrap();

        assert_eq!(decoded.windows[&WindowId::Plugins(host)], WinUi::default());
        assert_eq!(decoded.windows[&WindowId::Settings], WinUi::default());
        assert_eq!(decoded.open, open);
    }

    /// The analyzer is up whenever something is being analyzed, so a layout
    /// that recorded it as open would be answering a question that is not
    /// stored's to answer.
    #[test]
    fn the_analyzer_is_never_recorded_as_open() {
        let open = BTreeSet::from([WindowId::Rta]);

        let payload = encode_layout(
            &HashMap::from([(WindowId::Rta, window())]),
            &open,
            Attack::default(),
            Release::default(),
            None,
            SettingsTab::default(),
        )
        .unwrap();

        assert!(decode_layout(&payload).unwrap().open.is_empty());
    }

    #[test]
    fn old_layouts_use_the_original_rta_ballistics_and_first_settings_page() {
        let decoded = decode_layout(r#"{"version":1,"windows":[]}"#).unwrap();

        assert_eq!(decoded.rta_attack, Attack::Fast);
        assert_eq!(decoded.rta_release, Release::Medium);
        assert_eq!(decoded.dock_width, None);
        assert_eq!(decoded.settings_tab, SettingsTab::Meters);
    }

    #[test]
    fn dock_resize_tracks_its_left_edge_and_keeps_mixer_space() {
        assert_eq!(resized_dock(600.0, -100.0, 1920.0), 700.0);
        assert_eq!(resized_dock(600.0, 100.0, 1920.0), 500.0);
        assert_eq!(resized_dock(600.0, 1000.0, 1920.0), 320.0);
        assert_eq!(resized_dock(600.0, -2000.0, 1920.0), 1680.0);
    }

    #[test]
    fn focusing_compacts_order_and_places_selected_window_last() {
        let plugin = WindowId::Plugins(ChainHost::Port { id: PortId::new(7) });
        let mut windows = HashMap::from([
            (WindowId::Rta, WinUi { z: 100, ..window() }),
            (plugin, WinUi { z: 200, ..window() }),
        ]);

        bring_to_front(&mut windows, WindowId::Rta);

        assert_eq!(windows[&plugin].z, 0);
        assert_eq!(windows[&WindowId::Rta].z, 1);
    }

    #[test]
    fn stacking_changes_do_not_reorder_docked_windows() {
        let plugin = WindowId::Plugins(ChainHost::Port { id: PortId::new(7) });
        let mut present = vec![
            (
                plugin,
                WinUi {
                    dock_order: 0,
                    minimized: true,
                    z: 10,
                    ..window()
                },
            ),
            (
                WindowId::Rta,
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
            vec![plugin, WindowId::Rta]
        );
    }

    #[test]
    fn minimizing_a_floating_window_appends_without_losing_its_geometry() {
        let first = WindowId::Rta;
        let minimized = WindowId::Plugins(ChainHost::Port { id: PortId::new(7) });
        let floating = WinUi {
            floating: true,
            x: 321.0,
            y: 123.0,
            width: 700.0,
            height: 500.0,
            dock_order: 0,
            ..WinUi::default()
        };
        let mut windows = HashMap::from([
            (
                first,
                WinUi {
                    floating: false,
                    dock_order: 4,
                    ..window()
                },
            ),
            (minimized, floating),
        ]);

        order_in_dock(&mut windows, vec![first], minimized, 1);

        assert_eq!(windows[&first].dock_order, 0);
        assert_eq!(windows[&minimized].dock_order, 1);
        assert_eq!(
            windows[&minimized],
            WinUi {
                dock_order: 1,
                ..floating
            }
        );
    }

    #[test]
    fn docking_at_a_position_compacts_and_persists_dock_order() {
        let first = WindowId::Rta;
        let inserted = WindowId::Plugins(ChainHost::Port { id: PortId::new(7) });
        let last = WindowId::Plugins(ChainHost::Port { id: PortId::new(8) });
        let mut windows = HashMap::from([
            (
                first,
                WinUi {
                    floating: false,
                    dock_order: 20,
                    ..window()
                },
            ),
            (
                inserted,
                WinUi {
                    floating: true,
                    dock_order: 30,
                    ..window()
                },
            ),
            (
                last,
                WinUi {
                    floating: false,
                    dock_order: 40,
                    ..window()
                },
            ),
        ]);

        dock_window_at(&mut windows, vec![first, last], inserted, 1);

        assert_eq!(windows[&first].dock_order, 0);
        assert_eq!(windows[&inserted].dock_order, 1);
        assert_eq!(windows[&last].dock_order, 2);
        assert!(!windows[&inserted].floating);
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
        let resized = resized(
            window(),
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
        let resized = resized(
            window(),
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
        let resized = resized(
            window(),
            ResizeEdges::new(false, true, false, true),
            5000.0,
            5000.0,
            (1280.0, 720.0),
        );

        assert_eq!(resized.width, 1180.0);
        assert_eq!(resized.height, 640.0);
    }
}
