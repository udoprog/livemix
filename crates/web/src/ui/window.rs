//! A small window manager for the app's workspace, modelled on the X32's
//! on-screen display area.
//!
//! This is the whole of the surface below the status bar. There is no router
//! and no page beneath it: everything livemix shows is a window here, which is
//! why what an address used to name a window's own identity names instead —
//! [`WindowKind::Routing`] carries its filter, so two of them can be open on
//! different parts of the graph at once, and both are remembered.
//!
//! [`WindowManager`] hosts a set of panels that live *docked* in one of three
//! docks, or are *popped out* into a floating, draggable window (and popped back
//! in), or minimized into a title at their dock position. Which panels exist is
//! derived from application state — the mixer is simply always there, the RTA is
//! up whenever any channel has analysis enabled, and the rest are opened by a
//! press — while geometry, placement, minimize state, and stacking order are
//! persisted as the session's layout.
//!
//! The two side docks are given a share of the viewport each, independently, and
//! the centre takes whatever they leave over. Storing those shares as
//! percentages rather than as pixels is what keeps them shares — the browser
//! holds the invariant through a window resize without anything here being told
//! about it.
//!
//! Dragging reuses the full-viewport "catcher" idiom already used by the
//! context menus: while a drag is in progress a transparent
//! overlay captures `mousemove`/`mouseup`, so no manual event-listener
//! lifecycle is needed. The one listener this does keep is on the browser
//! window's own resize, because a floating window is placed against a viewport
//! that can shrink out from under it.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use api::{BusId, ChainHost, Direction, GlobalId, PluginId, PortId, SessionId};
use musli_web::web03::prelude::*;
use serde::{Deserialize, Serialize};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{HtmlElement, MouseEvent};
use yew::prelude::*;

use crate::components::{
    Attack, Config, ConfigTarget, Dsp, DspView, FIRST_VIEW, Feeding, GraphLinks, Inspector,
    MeterConfig, Mix, MixView, MixViewId, Plugins, PluginsMode, Release, Routing, Rta, Rules,
    Section, SessionConfig, Settings, SettingsTab, SidechainsWindow,
};
use crate::error::{Error, ErrorSink, Message};
use crate::l10n::{L10n, args};
use crate::state::{Change, Global, Listener};
use crate::stored::is_default;
use crate::ui::ContextMenu;

/// Identifies a managed window. Add a variant here (plus its presence rule and
/// content in [`WindowManager::view`]) to host another panel.
///
/// The order of the variants is the order windows break ties in, both for
/// stacking and for their position in a dock, so the mixer leads.
///
/// Everything livemix shows is one of these. There is no router and no page
/// beneath them: what a route used to name, a window's own identity names —
/// which is why the routing matrix carries its filter here rather than in a
/// path, and why two of them can be open on different parts of the graph at
/// once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum WindowKind {
    /// One mixing surface. There may be several, each a saved arrangement of
    /// the same mixer, so which one is part of the window's identity.
    Mix(MixViewId),
    /// The realtime analyzer.
    Rta,
    /// The plugin chains of one host: the rail of slots, the gaps between them,
    /// and the button that adds one. What a slot *does* is not here — see
    /// [`WindowKind::Plugin`].
    Plugins(ChainHost),
    /// The controls of one effect.
    ///
    /// Its own window rather than half of the one above, because the chain and
    /// the effect are looked at for different lengths of time: the rail says
    /// where a thing sits in the signal and is read once, and the controls are
    /// what a mix is worked on. Together, the rail took a column of every window
    /// that held an effect, whether or not anybody was still asking where it
    /// was.
    ///
    /// Identified by the effect and not merely aimed at one, unlike the edit
    /// window: two effects side by side is a thing to want — an equalizer above
    /// the compressor it feeds, or the same equalizer on two strips — and it is
    /// the window's identity that decides whether that is possible.
    Plugin(ChainHost, PluginId),
    /// The routing matrix, showing the part of the graph its filter names.
    Routing(RoutingFilter),
    /// Every sidechain link there is: which strip keys which detector.
    ///
    /// Filterless, unlike the routing matrix, because a plugin has exactly one
    /// detector — the grid is one-hot down each column and is already as small
    /// as the links make it.
    Sidechains,
    /// The links between one side of livemix and the rest of the graph,
    /// filtered to the part of it the window is showing.
    Graph(GraphFilter),
    /// Everything about livemix that is a setting rather than a mix.
    Settings,
    /// What the graph says about itself: every node, its ports, and the whole
    /// property set each of them published.
    ///
    /// One of it, and unaimed: it is a reference to look things up in, and
    /// which row was open is a fact about a graph id, which belongs to one run
    /// of the daemon. Two of them would be two copies of the same list.
    Inspector,
    /// What one livemix port is wired to, as the rules that say so.
    ///
    /// Filtered like the links window rather than aimed like the edit window:
    /// two ports' rules side by side is how a stereo pair is written, and a
    /// window per port is what makes that possible.
    Rules(RulesFilter),
    /// What one strip *is*: its name, its layout, its colours, where it meters.
    ///
    /// One window whatever it is pointed at, like the analyzer and unlike the
    /// plugin chains: the strip it is editing is a thing it is shown, not a
    /// thing it is. Two of them would be two answers to "what is being edited",
    /// and the press that opens it always names one.
    Config,
    /// What the DSP is spending of each cycle, and what it has already dropped.
    ///
    /// A dialog until it was one of the last two, which was the wrong shape for
    /// it twice over: a reading that moves every second is something to leave up
    /// beside the mixer while changing what is on it, and a dialog is the one
    /// thing that cannot be. Watching the load while adding the plugin that
    /// causes it meant closing the load to reach the plugin.
    Dsp,
    /// What one session *is*: its name, the colours the picker draws it in, who
    /// is in it, and the button that unmakes it.
    ///
    /// Aimed rather than identified, exactly like [`WindowKind::Config`] and for
    /// the same reason: the session it is showing is something it is handed by
    /// a press, and two of them would be two answers to which session is being
    /// named.
    Session,
}

/// Which part of the graph one routing window is showing.
///
/// This is the window's identity, not a setting on it: opening the routes for a
/// port twice lands on the window already showing them, and opening them for a
/// different port is a different window. Nothing is filtered by default, which
/// is the whole matrix.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct RoutingFilter {
    /// Only the routes leaving this port, or [`PortId::EMPTY`] for all of them.
    pub(crate) from: PortId,
    /// Only the routes arriving at this port, or [`PortId::EMPTY`] for all.
    pub(crate) to: PortId,
    /// Only the routes through this bus.
    pub(crate) bus: Option<BusId>,
}

impl RoutingFilter {
    /// Everything one port is wired to, on the side it is wired from.
    pub(crate) fn port(direction: Direction, port_id: PortId) -> Self {
        match direction {
            Direction::Input => Self {
                from: port_id,
                ..Self::default()
            },
            Direction::Output => Self {
                to: port_id,
                ..Self::default()
            },
        }
    }

    /// Everything routed through one bus.
    pub(crate) fn bus(bus_id: BusId) -> Self {
        Self {
            bus: Some(bus_id),
            ..Self::default()
        }
    }
}

/// Which part of one side of the graph a links window is showing.
///
/// The window's identity for the same reason a [`RoutingFilter`] is: the links
/// for one port twice is the window already showing them, and the links for a
/// different port is a different window. The side is part of it because the two
/// sides are separate windows — livemix's inputs are wired from the graph, its
/// outputs to it, and a matrix showing both at once would be two matrices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct GraphFilter {
    /// Which side of livemix is being wired.
    pub(crate) direction: Direction,
    /// Only the links of this port, or [`PortId::EMPTY`] for the whole side.
    pub(crate) port: PortId,
}

impl GraphFilter {
    /// The whole of one side, which is what the status bar opens.
    pub(crate) fn side(direction: Direction) -> Self {
        Self {
            direction,
            port: PortId::EMPTY,
        }
    }

    /// What one port is wired to out in the graph.
    pub(crate) fn port(direction: Direction, port: PortId) -> Self {
        Self { direction, port }
    }
}

/// Which links a rules window is showing.
///
/// The window's identity for the reason a [`GraphFilter`] is, and one field
/// rather than two: a link is attached to a port, and a port is on exactly one
/// side of livemix, so naming the port names the side with it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct RulesFilter {
    /// Only the links on this port, or [`PortId::EMPTY`] for every link there
    /// is.
    pub(crate) port: PortId,
}

impl RulesFilter {
    /// The rules on one port.
    pub(crate) fn port(port: PortId) -> Self {
        Self { port }
    }
}

/// Which of the three docks a window lives in when it is not floating.
///
/// The sides are given a share of the viewport each and hold panels; the centre
/// takes everything they leave over and is where the mixer lives, which is what
/// makes it the surface rather than a panel beside one.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum DockSide {
    Left,
    Center,
    #[default]
    Right,
}

impl DockSide {
    /// In the order they are laid out across the workspace.
    const ALL: [Self; 3] = [Self::Left, Self::Center, Self::Right];

    /// The order a drag is offered them in. The sides are asked first, so the
    /// corner where a side's strip meets the centre's edge band belongs to the
    /// side: the strip is a region aimed at, the band is one passed through on
    /// the way to it.
    const HIT_ORDER: [Self; 3] = [Self::Left, Self::Right, Self::Center];

    /// The class that places this dock in the workspace row.
    fn class(self) -> &'static str {
        match self {
            DockSide::Left => "window-dock-left",
            DockSide::Center => "window-dock-center",
            DockSide::Right => "window-dock-right",
        }
    }

    /// Which side of the centre this dock's seam is on. The centre has no seam
    /// of its own — it is bounded by the two the sides bring — so it answers
    /// with the left one rather than a third name nothing draws.
    fn seam_class(self) -> &'static str {
        match self {
            DockSide::Right => "window-dock-seam-right",
            DockSide::Left | DockSide::Center => "window-dock-seam-left",
        }
    }

    /// Where this dock keeps its stored width, if it has one. The centre has
    /// none: it is what the sides leave over, and a number of its own would be
    /// a second answer to a question already settled.
    fn width_index(self) -> Option<usize> {
        match self {
            DockSide::Left => Some(0),
            DockSide::Center => None,
            DockSide::Right => Some(1),
        }
    }

    /// What this dock is called in the key its width is stored under, and the
    /// same answer read back. `None` for the centre, for the reason
    /// [`Self::width_index`] answers `None`: it has no width of its own to key.
    fn field(self) -> Option<api::ConfigField> {
        match self {
            DockSide::Left => Some(api::ConfigField::Left),
            DockSide::Center => None,
            DockSide::Right => Some(api::ConfigField::Right),
        }
    }

    fn from_field(field: api::ConfigField) -> Option<Self> {
        match field {
            api::ConfigField::Left => Some(DockSide::Left),
            api::ConfigField::Right => Some(DockSide::Right),
            _ => None,
        }
    }

    /// Whether a drag at this point over the workspace is asking to be docked
    /// here, given how far in from this dock's edges the drop region reaches.
    ///
    /// Measured against the workspace rather than against the dock's own box, so
    /// that a dock which is not on screen can still be aimed at without a drag
    /// having to make three empty docks appear first.
    ///
    /// What the bands are for is a *deadzone*: the docks are the entire
    /// workspace, so a drop offered wherever the pointer happened to be made
    /// undocking by dragging impossible — a window came out of a dock and was
    /// immediately over the region that would put it straight back. The centre
    /// provides that deadzone by claiming only its top and bottom edges, which
    /// leaves the whole middle of the screen free to drag through. That is why
    /// the sides do not need to be narrow: each takes the entire strip it
    /// occupies, so a window is dropped into one by pulling it roughly over
    /// where it is going rather than all the way to the edge of the screen.
    ///
    /// The centre's two edges are not alike, which is why there are two numbers:
    /// `near` is its top, where a tabbed centre reaches all the way down past
    /// its tab strip, since a row of tabs is a thing to aim at and hitting it
    /// should not mean hitting a hairline above it. `far` is its bottom, which
    /// has nothing to aim at and stays the bare deadzone edge. A side dock has
    /// one edge and uses `near` for it.
    fn contains_pointer(
        self,
        rect: &web_sys::DomRect,
        x: f64,
        y: f64,
        near: f64,
        far: f64,
    ) -> bool {
        if x < rect.left() || x > rect.right() || y < rect.top() || y > rect.bottom() {
            return false;
        }

        match self {
            DockSide::Left => x <= rect.left() + near,
            DockSide::Right => x >= rect.right() - near,
            DockSide::Center => y <= rect.top() + near || y >= rect.bottom() - far,
        }
    }
}

/// What the workspace itself is stored under. Each window is a key of its own
/// beside this one; see [`api::window_key`].
const LAYOUT_KEY: api::ConfigKey = api::ConfigField::Layout.key();

/// Where the windows are is the clearest thing a session owns: joining one is
/// meant to put the surface back the way that session left it.
const LAYOUT_SCOPE: api::ConfigScope = api::ConfigScope::Session;

/// Bumped when a stored layout would be read wrongly rather than merely
/// incompletely.
///
/// Version 2 is where the dock's width stopped being a pixel count and became a
/// share of the viewport: a `600` read as a percentage is not a smaller dock, it
/// is the whole screen. Version 3 is where a third dock appeared between the
/// other two and the mixer moved into it: a layout from before it puts the
/// surface in a twenty-percent side dock, which is not a slightly different
/// arrangement of the same thing.
/// Version 4 is mixers becoming ordinary windows. Before it, the mixer was
/// always on screen and so was never recorded as open; a layout from then lists
/// no mixer at all, and read as-is it would come back with an empty workspace
/// rather than with the surface it was left showing.
/// Version 5 is every key in the payload becoming kebab-case, which every
/// multi-word field renames. Read as-is, an older payload has none of them and
/// each falls back to its default — a surface that came up in the shipped
/// arrangement while claiming to be the one that was stored.
///
/// Version 6 is the windows leaving this payload for a row each. What is left
/// here does not overlap with what version 5 held at all, so an older payload is
/// not merely read incompletely: it describes an arrangement that is no longer
/// stored in one place. Databases from before it have the row deleted outright;
/// see `2026-07-29-00-window-rows.sql`.
const LAYOUT_VERSION: u32 = 6;

/// Bumped when one window's stored row would be read wrongly. It is versioned
/// separately from the workspace holding it, because the two are separate rows
/// now and a change to one is not a change to the other.
const WINDOW_VERSION: u32 = 1;

/// What a press is asking of a window.
///
/// An explicit choice rather than a sentinel, because the two are genuinely
/// different intentions: a button that stands for a window toggles it, while a
/// press that *names what to look at* — the routes for this port, this effect —
/// has asked to see that thing, and a window already up is not an answer to
/// close it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Press {
    /// Open it, or put it away if it is already up.
    Toggle,
    /// Open it, whatever it was doing.
    Show,
    /// Put it away, whatever it was doing.
    ///
    /// Not a toggle: this is asked by things that are *finished* with a window —
    /// its close button, or an action that consumed what it was showing — and a
    /// toggle arriving when the window is somehow already closed would reopen
    /// the very thing being dismissed.
    Close,
    /// Open the edit window on one particular strip.
    ShowConfig(ConfigTarget),
    /// Open the session window on one particular session.
    ShowSession(SessionId),
    /// Open the inspector on one particular graph object.
    Inspect(GlobalId),
    /// Replace the pressed window with another, in its place.
    ///
    /// What a filter names is the window's identity, so narrowing one to a port
    /// is not a setting being changed — it is a different window. This is how it
    /// is nonetheless done *in place*: the old one goes, the new one takes the
    /// box it was occupying, and what the eye sees is one panel that changed
    /// what it is showing.
    Retarget(WindowKind),
}

/// Which of the deliberately-opened windows are open, and how to open one.
///
/// The analyzer's presence is derived from state — it is up whenever something
/// is being analyzed — and the mixer's is not a question at all, but everything
/// else is opened by a press, so the set has to live somewhere the surface doing
/// the pressing and the window manager can both see. It is owned by the app and
/// handed down as context, which is also what lets a window's own close button
/// reach it.
#[derive(Clone, PartialEq)]
pub(crate) struct OpenWindows {
    open: Rc<BTreeSet<WindowKind>>,
    /// Changes only when an open/close action should be persisted.
    revision: u64,
    /// The strip the edit window was last asked to work on.
    ///
    /// There is no companion for the effects windows: which effect one is
    /// showing is the *window's* own state, written into the layout by the press
    /// that named it, because there is one of those windows per host and what it
    /// is showing has to survive being rebuilt. This is here instead of there
    /// because there is exactly one edit window, so what it is aimed at cannot
    /// be kept beside a window that may not exist yet.
    config: Option<ConfigTarget>,
    /// The session the session window was last asked to name, kept here for
    /// exactly the reason `config` is: there is one of that window too.
    session: Option<SessionId>,
    /// The graph object the inspector was last asked to show, and the press
    /// that asked. Transient like `shown` and unlike `config`: a graph id is
    /// this run of the daemon's, so there is nothing here worth storing.
    inspect: Option<(GlobalId, u64)>,
    /// The window a press just replaced, and what replaced it, so the manager
    /// can hand the new one the box the old one was in. Read once, by the one
    /// thing that acts on it, like `config`.
    retarget: Option<(WindowKind, WindowKind)>,
    /// The window the last press asked to *see*, whether or not that press was
    /// what opened it.
    ///
    /// Being open is not the same as being looked at. In the centre the windows
    /// take turns and only the front one is drawn, so a press naming one that is
    /// already open behind another did nothing at all until this said which one
    /// had been asked for.
    shown: Option<WindowKind>,
    press: Callback<(WindowKind, Press)>,
    set: Callback<Rc<BTreeSet<WindowKind>>>,
}

impl OpenWindows {
    pub(crate) fn new(
        open: Rc<BTreeSet<WindowKind>>,
        revision: u64,
        config: Option<ConfigTarget>,
        session: Option<SessionId>,
        inspect: Option<(GlobalId, u64)>,
        retarget: Option<(WindowKind, WindowKind)>,
        shown: Option<WindowKind>,
        press: Callback<(WindowKind, Press)>,
        set: Callback<Rc<BTreeSet<WindowKind>>>,
    ) -> Self {
        Self {
            open,
            revision,
            config,
            session,
            inspect,
            retarget,
            shown,
            press,
            set,
        }
    }

    /// The window the last press asked to see. See [`Self::shown`].
    #[inline]
    fn asked_for(&self) -> Option<WindowKind> {
        self.shown
    }

    /// Make any press on a window, for a caller that already knows which.
    #[inline]
    fn press(&self, id: WindowKind, press: Press) {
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
        self.retarget
    }

    /// Open a window, or close it if it is already open.
    #[inline]
    pub(crate) fn toggle_window(&self, id: WindowKind) {
        self.press.emit((id, Press::Toggle));
    }

    /// Open a window, whatever it was doing.
    #[inline]
    pub(crate) fn show(&self, id: WindowKind) {
        self.press.emit((id, Press::Show));
    }

    /// Put a window away. See [`Press::Close`].
    #[inline]
    pub(crate) fn close(&self, id: WindowKind) {
        self.press.emit((id, Press::Close));
    }

    /// Open the window for a host, or close it if it is already open.
    #[inline]
    pub(crate) fn toggle(&self, host: ChainHost) {
        self.toggle_window(WindowKind::Plugins(host));
    }

    /// Open one effect's own window.
    ///
    /// The chain it belongs to is *not* opened with it: what a press on a slot
    /// asks for is that effect's controls, and a rail is only in the way of
    /// them. Opening the rail is its own press — see [`Self::toggle`].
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
    ///
    /// Opens rather than toggles, like every press that names what to look at:
    /// pressing the cog on a *different* strip while the window is up is asking
    /// to edit that one, not asking for the window to go away.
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
    ///
    /// Opens rather than toggles, for the reason [`OpenWindows::edit`] does:
    /// pressing the cog beside a *different* session is asking to name that one.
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

    /// Show one graph object in the inspector, opening it if it is not up.
    ///
    /// Opens rather than toggles: this is a press that names something to look
    /// at, and the thing pressed is a name in another window rather than a
    /// button standing for this one.
    #[inline]
    pub(crate) fn inspect(&self, id: GlobalId) {
        self.press(WindowKind::Inspector, Press::Inspect(id));
    }

    /// What the inspector was last asked to show.
    #[inline]
    fn inspecting(&self) -> Option<(GlobalId, u64)> {
        self.inspect
    }

    #[inline]
    pub(crate) fn is_open(&self, host: ChainHost) -> bool {
        self.open.contains(&WindowKind::Plugins(host))
    }

    #[inline]
    pub(crate) fn contains(&self, id: WindowKind) -> bool {
        self.open.contains(&id)
    }

    /// Make the open windows match a saved layout exactly.
    fn set_open(&self, open: BTreeSet<WindowKind>) {
        if *self.open != open {
            self.set.emit(Rc::new(open));
        }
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
    /// popped out. A settings page is paragraphs of explanation where an
    /// analyzer is a graph, so one size for all of them is wrong for at least
    /// one of them.
    fn default_ui(self) -> WinUi {
        let (width, height) = match self {
            WindowKind::Settings => (768.0, 672.0),
            WindowKind::Config => (520.0, 640.0),
            WindowKind::Session => (480.0, 560.0),
            WindowKind::Dsp => (480.0, 640.0),
            WindowKind::Mix(_) => (1024.0, 720.0),
            WindowKind::Routing(_) | WindowKind::Graph(_) | WindowKind::Sidechains => {
                (1024.0, 640.0)
            }
            // Wide enough for a rule and the ports it matches without either
            // wrapping: a rule is read as one line, and so is a match.
            WindowKind::Rules(_) => (640.0, 640.0),
            // Taller than it is wide: it is a list read down, and a property
            // value is a line of text that would rather wrap than be cut.
            WindowKind::Inspector => (560.0, 720.0),
            WindowKind::Rta => (672.0, 608.0),
            // The rail alone, which is a column of slots: narrow, and as tall as
            // the chain it is holding.
            WindowKind::Plugins(_) => (272.0, 608.0),
            // What the rail used to be drawn beside. The plot of a curve and the
            // controls under it, with nothing else in the box now.
            WindowKind::Plugin(..) => (560.0, 608.0),
        };

        WinUi {
            dock: self.default_dock(),
            width,
            height,
            dock_height: self.dock_height_hint(),
            ..WinUi::default()
        }
    }

    /// A stable identity for the virtual DOM.
    ///
    /// Without one, Yew reconciles a list of windows *by position*: a dock whose
    /// contents shift — the centre changing which tab is up, a drop slot
    /// appearing mid-drag, a window being minimized — has every window after the
    /// change diffed against a different window's markup, and the whole run
    /// re-rendered to sort it out. Keyed, each is matched against itself and the
    /// ones that did not move are left alone.
    ///
    /// Derived from the identity rather than from a counter, because that is
    /// exactly what has to be stable across renders: two routing windows on
    /// different parts of the graph are different windows and must not be
    /// reconciled against each other.
    fn key(self) -> String {
        match self {
            WindowKind::Mix(view) => format!("mix:{view}"),
            WindowKind::Rta => "rta".to_owned(),
            WindowKind::Sidechains => "sidechains".to_owned(),
            WindowKind::Settings => "settings".to_owned(),
            WindowKind::Config => "config".to_owned(),
            WindowKind::Session => "session".to_owned(),
            WindowKind::Rules(rules) => format!("rules:{}", rules.port),
            WindowKind::Inspector => "inspector".to_owned(),
            WindowKind::Dsp => "dsp".to_owned(),
            WindowKind::Graph(graph) => format!(
                "graph:{}:{}",
                match graph.direction {
                    Direction::Input => "in",
                    Direction::Output => "out",
                },
                graph.port,
            ),
            WindowKind::Routing(filter) => format!(
                "routing:{}:{}:{}",
                filter.from,
                filter.to,
                match filter.bus {
                    Some(bus) => bus.to_string(),
                    None => String::new(),
                },
            ),
            WindowKind::Plugins(ChainHost::Port { id }) => format!("plugins:port:{id}"),
            WindowKind::Plugins(ChainHost::Bus { id }) => format!("plugins:bus:{id}"),
            WindowKind::Plugin(ChainHost::Port { id }, plugin) => {
                format!("plugin:port:{id}:{plugin}")
            }
            WindowKind::Plugin(ChainHost::Bus { id }, plugin) => {
                format!("plugin:bus:{id}:{plugin}")
            }
        }
    }

    /// The same window showing everything, when this one is showing a part.
    ///
    /// `None` for a window that is not filtered — either because it already
    /// shows all of what it is about, or because it has nothing to filter.
    fn unfiltered(self) -> Option<Self> {
        match self {
            WindowKind::Routing(filter) if filter != RoutingFilter::default() => {
                Some(WindowKind::Routing(RoutingFilter::default()))
            }
            WindowKind::Rules(rules) if !rules.port.is_empty() => {
                Some(WindowKind::Rules(RulesFilter::default()))
            }
            WindowKind::Graph(graph) if !graph.port.is_empty() => {
                Some(WindowKind::Graph(GraphFilter::side(graph.direction)))
            }
            _ => None,
        }
    }

    /// The dock a window belongs to when it is docked.
    ///
    /// The centre is for whatever wants the whole of the room: the mixer, which
    /// is the surface rather than a panel beside it, and the wide matrices,
    /// which are tables read across and would either be squeezed by a side dock
    /// or squeeze the mixer from one. They take turns there as tabs, which is
    /// what the centre does with more than one thing in it — and is the right
    /// reading of them, since a matrix is looked *at* rather than worked
    /// alongside.
    ///
    /// Nothing opens floating any more. Windows float by being dragged out, so
    /// that where a window opens is somewhere it can be put back to rather than
    /// a position it was dropped at with nothing to dock it against.
    fn default_dock(self) -> DockSide {
        match self {
            WindowKind::Mix(_)
            | WindowKind::Routing(_)
            | WindowKind::Graph(_)
            | WindowKind::Sidechains => DockSide::Center,
            _ => DockSide::Right,
        }
    }

    /// The height a window is given when it first appears in a dock.
    ///
    /// A panel opening into a share of whatever its neighbours were using is a
    /// panel whose size is decided by what else happens to be open, so each
    /// says what it needs instead. The mixer is the exception and answers
    /// `None`: it is the surface, and in the centre it takes the room.
    fn dock_height_hint(self) -> Option<f64> {
        match self {
            WindowKind::Mix(_) => None,
            WindowKind::Settings => Some(560.0),
            WindowKind::Config => Some(560.0),
            WindowKind::Session => Some(440.0),
            WindowKind::Rules(_) => Some(560.0),
            WindowKind::Inspector => Some(560.0),
            // Tall enough for the headroom bar, the cycle times and the
            // counters at once: it is read as one reading, and a panel that
            // showed two thirds of it would be scrolled every time it is
            // glanced at.
            WindowKind::Dsp => Some(560.0),
            WindowKind::Rta => Some(440.0),
            WindowKind::Plugins(_) => Some(360.0),
            WindowKind::Plugin(..) => Some(520.0),
            WindowKind::Routing(_) | WindowKind::Graph(_) | WindowKind::Sidechains => Some(560.0),
        }
    }

    /// The icon this window wears wherever it is named: in its own titlebar, on
    /// its tab, and on the status bar button that opens it.
    ///
    /// One answer rather than three, so the button you press and the thing that
    /// appears cannot come to wear different pictures.
    pub(crate) fn icon(self) -> &'static str {
        match self {
            WindowKind::Mix(_) => "adjustments-vertical",
            WindowKind::Rta => "chart-bar",
            WindowKind::Config => "adjustments-vertical",
            // The same chip the status bar's indicator wears, which is the
            // button that opens this.
            WindowKind::Dsp => "cpu-chip",
            // A session is a name and a pair of colours before it is anything
            // else, which is what an identity card says.
            WindowKind::Session => "identification",
            // A rule is what makes the connection, which is what the cells it
            // holds in the patchbay wear too.
            WindowKind::Rules(_) => "bolt",
            // What this is *for* is reading a graph object's properties, and a
            // list is what it draws.
            WindowKind::Inspector => "list-bullet",
            // The chain and one link of it wear the same picture, since the
            // second is opened from the first and the pair is one subject.
            WindowKind::Plugins(_) | WindowKind::Plugin(..) => "puzzle-piece",
            WindowKind::Routing(_) => "arrows-right-left",
            WindowKind::Sidechains => "arrow-turn-down-right",
            WindowKind::Graph(graph) => match graph.direction {
                Direction::Input => "arrow-right-end-on-rectangle",
                Direction::Output => "arrow-right-start-on-rectangle",
            },
            WindowKind::Settings => "cog-6-tooth",
        }
    }

    /// Whether the window offers a close button. All of them do.
    ///
    /// The mixer used to be the exception, on the grounds that it is the surface
    /// everything else is arranged around. That stopped being a reason once
    /// there was more than one of them: it made the *first* mixer a tab you
    /// could not get rid of, whether or not it was the one you wanted, and
    /// opening another is a press on the status bar rather than something you
    /// need an existing mixer to reach.
    fn closable(self) -> bool {
        true
    }

    /// The title shown in the window's titlebar.
    ///
    /// A routing window is titled after what it is filtered to, because that is
    /// what tells two of them apart — this is the one thing the address bar used
    /// to say and now nothing else does.
    fn title(self, global: &Global, l10n: &L10n) -> String {
        match self {
            WindowKind::Mix(_) => l10n.text("window-mix"),
            WindowKind::Rta => l10n.text("window-rta"),
            WindowKind::Sidechains => l10n.text("window-sidechains"),
            WindowKind::Settings => l10n.text("window-settings"),
            WindowKind::Config => l10n.text("window-config"),
            WindowKind::Dsp => l10n.text("window-dsp"),
            WindowKind::Session => l10n.text("window-session"),
            WindowKind::Inspector => l10n.text("window-inspector"),
            // Named after the port it is showing, the way the links window is:
            // that is what tells two of them apart.
            WindowKind::Rules(rules) => {
                if rules.port.is_empty() {
                    return l10n.text("window-rules");
                }

                let ports = global.ports().borrow();

                let name = ports
                    .get(&rules.port)
                    .map(|p| p.name.as_str())
                    .unwrap_or("?");

                l10n.msg("window-rules-port", &args([("name", name)]))
            }
            // Named after the port when it is showing one, the same way a
            // routing window is: that is what tells two of them apart.
            WindowKind::Graph(graph) => {
                let side = match graph.direction {
                    Direction::Input => "window-graph-inputs",
                    Direction::Output => "window-graph-outputs",
                };

                if graph.port.is_empty() {
                    return l10n.text(side);
                }

                let ports = global.ports().borrow();
                let name = ports
                    .get(&graph.port)
                    .map(|p| p.name.as_str())
                    .unwrap_or("?");

                l10n.msg(
                    "window-graph-port",
                    &args([("side", l10n.text(side).as_str()), ("name", name)]),
                )
            }
            WindowKind::Routing(filter) => {
                if let Some(bus_id) = filter.bus {
                    let buses = global.buses().borrow();
                    let name = buses.get(&bus_id).map(|b| b.name.as_str()).unwrap_or("?");

                    return l10n.msg("window-routing-bus", &args([("name", name)]));
                }

                let port = [
                    (Direction::Input, filter.from),
                    (Direction::Output, filter.to),
                ]
                .into_iter()
                .find(|(_, id)| !id.is_empty());

                let Some((direction, port_id)) = port else {
                    return l10n.text("window-routing");
                };

                let ports = global.ports().borrow();
                let name = ports.get(&port_id).map(|p| p.name.as_str()).unwrap_or("?");

                l10n.msg(
                    "window-routing-port",
                    &args([("direction", direction.port_name()), ("name", name)]),
                )
            }
            WindowKind::Plugins(ChainHost::Port { id }) => {
                let ports = global.ports().borrow();
                let direction = ports.get(&id).map(|p| p.direction.long()).unwrap_or("?");
                let name = ports.get(&id).map(|p| p.name.as_str()).unwrap_or("?");

                l10n.msg(
                    "window-fx-port",
                    &args([("direction", direction), ("name", name)]),
                )
            }
            WindowKind::Plugins(ChainHost::Bus { id }) => {
                let buses = global.buses().borrow();
                let name = buses.get(&id).map(|b| b.name.as_str()).unwrap_or("?");

                l10n.msg("window-fx-bus", &args([("name", name)]))
            }
            // Titled after the effect *and* the strip it runs on, because that
            // is what tells two of these apart — and the pair is what a press on
            // a slot names.
            WindowKind::Plugin(host, plugin_id) => {
                let plugins = global.plugins().borrow();

                let Some(plugin) = plugins.chain(host).iter().find(|p| p.id == plugin_id) else {
                    return l10n.text("window-fx-plugin-gone");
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

                l10n.msg(
                    "window-fx-plugin",
                    &args([("kind", plugin.kind.label().to_owned()), ("name", name)]),
                )
            }
        }
    }
}

/// Per-window view state: where the window currently lives.
///
/// `Clone` and not `Copy`: what an inspecting window has open is a set, and it
/// belongs here beside everything else about that window rather than in a map
/// of its own that the layout would have to be told about separately.
#[derive(Debug, Clone, PartialEq)]
struct WinUi {
    /// Whether the window is popped out into a floating box (vs docked).
    floating: bool,
    /// Which dock the window sits in, and which one its minimized title sits
    /// in. Kept while floating so that docking it again puts it back where it
    /// came from.
    dock: DockSide,
    /// The floating box's top-left in viewport pixels. Only meaningful while
    /// `floating`; a window that has never been placed is centred on pop-out.
    x: f64,
    y: f64,
    /// Floating dimensions are application state rather than native CSS resize
    /// state, so moving or rerendering a window cannot reset them.
    width: f64,
    height: f64,
    /// Whether `width`/`height` were chosen by hand. Until they are, a pop-out
    /// is sized from the window's own hint, which is what lets the settings
    /// pages open wider than an analyzer without either of them ever forgetting
    /// a size that was set deliberately.
    sized: bool,
    /// An explicit height for the window while docked. `None` leaves it sharing
    /// the dock with its neighbours, which is the arrangement a dock that has
    /// never been adjusted is in.
    dock_height: Option<f64>,
    /// Whether only this window's title is shown in the dock.
    minimized: bool,
    /// Whether the window is filling the whole workspace. Kept apart from
    /// `floating` so that unmaximizing puts it back exactly where it was rather
    /// than leaving it loose in the middle of the screen.
    maximized: bool,
    /// Position among windows in the dock, including minimized titles. This is
    /// independent of `z`, which only controls overlapping floating windows.
    dock_order: u32,
    /// Relative stacking order. Larger values are in front.
    z: u32,
    /// Which effect a plugin window is editing. `None` for every other kind of
    /// window, which have nothing of the sort to remember.
    ///
    /// Here rather than in the component for the same reason `settings_tab` is
    /// here: what a window is showing is part of the arrangement a session puts
    /// back, and a panel that reopened on a different effect each time would be
    /// losing the one thing the last press of it decided. The settings page is a
    /// field of the layout because there is one settings window; this is per
    /// window because there is a plugin window per host.
    selected: Option<PluginId>,
    /// Which section of an equalizer that effect's controls are showing, when it
    /// is one. Beside `selected` and not inside it: it is the same kind of fact
    /// about the same window, one level finer — the slot, and then the part of
    /// the slot being worked on.
    section: Option<Section>,
    /// Which nodes and ports an inspector window has been toggled open or shut,
    /// and which node group a links window has expanded.
    ///
    /// These name PipeWire globals rather than anything livemix owns, and a
    /// global id belongs to one *run* of the daemon: after a restart the same
    /// number is whatever object inherited it, so what comes back may be a
    /// triangle opened against something else. They are stored all the same,
    /// because the layout is the session's and the session is one arrangement
    /// looked at from however many screens are on it — what is worth having is
    /// the other screen following, and what a restart costs is one row open
    /// that nobody opened. An id that names nothing at all simply expands
    /// nothing, which is how these windows come up anyway.
    toggled: BTreeSet<GlobalId>,
    expanded: Option<GlobalId>,
    /// Which settings page is showing, for the window that has pages.
    ///
    /// These next few used to be fields of the *layout*, on the grounds that
    /// there is one of each of those windows so there is one answer. That is
    /// still true, but it is no longer a fact about identity — a window is
    /// identified by a number now and "there is one settings window" is a rule
    /// the manager keeps by looking (see [`WindowManager::find`]). So what a
    /// window is aimed at belongs to the window, like everything else about it,
    /// and changing it writes that window's row rather than the arrangement of
    /// all of them.
    settings_tab: SettingsTab,
    /// The strip the edit window is aimed at.
    config_target: Option<ConfigTarget>,
    /// The session the session window is naming.
    session_target: Option<SessionId>,
    /// The detector whose keying the sidechain window is showing beneath its
    /// grid.
    sidechain_target: Option<(ChainHost, PluginId)>,
    /// What stretch of its history the DSP chart is showing, and how much of it
    /// at a time.
    dsp_view: DspView,
    /// How the analyzer's bars rise and fall.
    rta_attack: Attack,
    rta_release: Release,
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
            dock_height: None,
            minimized: false,
            maximized: false,
            dock_order: 0,
            z: 0,
            selected: None,
            section: None,
            toggled: BTreeSet::new(),
            expanded: None,
            settings_tab: SettingsTab::default(),
            config_target: None,
            session_target: None,
            sidechain_target: None,
            dsp_view: DspView::default(),
            rta_attack: Attack::default(),
            rta_release: Release::default(),
        }
    }
}

/// One window of the workspace: what it shows, and everything about how it is
/// shown.
///
/// What a window *is* used to be its identity — the manager was a map keyed by
/// `WindowKind` — which meant the identity of every window changed shape
/// whenever a new kind was added, two windows could never show the same thing,
/// and "there is one settings window" was true by construction rather than by
/// intent. A window is a number now, and what it shows is something it carries.
#[derive(Debug, Clone, PartialEq)]
struct Window {
    /// What this window shows.
    kind: WindowKind,
    /// Where it is and what it is aimed at.
    ui: WinUi,
    /// Whether it is on the workspace at all.
    ///
    /// A closed window keeps its record, so reopening one puts it back exactly
    /// where it was left rather than positioning it afresh. That is the whole
    /// reason this is a flag rather than the record simply being gone — and it
    /// is why [`WindowManager::prune`] exists, since a record whose subject has
    /// been removed is one nothing will ever open again.
    open: bool,
}

impl Window {
    /// A new window showing `kind`, placed where that kind asks to be placed,
    /// and **closed**.
    ///
    /// Closed because most of what makes a window is not a press: the settings
    /// page, the analyzer's ballistics and the DSP chart's zoom all arrive as
    /// values to record, and each has to find the window that holds it or make
    /// one. A window conjured *open* by one of those is a panel appearing
    /// because something was remembered about it. Opening is [`Press`], and it
    /// is what says so.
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
}

/// That this session has been arranged at all.
///
/// Nothing else. The windows are a `window[0x…]` row each and the dock widths a
/// `dock.left` / `dock.right` row each, so what is left here is a fact with no
/// value attached: no row means a session nobody has touched, which comes up
/// showing what livemix ships, and a row with nothing beside it means a
/// workspace somebody emptied. Those are different, and both have to be
/// storable — which is the whole of why this row still exists.
///
/// It is written once, and only ever again on a version bump. That is the point
/// of it holding nothing that moves: everything that a hand can drag lives in a
/// row of its own, so the row that says "arranged" is not rewritten by the
/// dragging.
///
/// Kebab-case, like every key livemix stores. Declared on the type rather than
/// field by field so that a field added later is spelled like the ones beside
/// it without anybody having to remember.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct StoredLayout {
    version: u32,
}

/// The edit window's aim, as stored.
///
/// A kind and up to two identifiers rather than one string, for the same reason
/// [`StoredFilter`] is shaped that way: what is being edited is named by what it
/// is, and a route is named by both ends of it.
// `PartialEq` so that `is_default` can ask whether the field holding one is
// worth writing; see `crate::stored`.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum StoredConfigTarget {
    Port { port: String },
    Bus { bus: String },
    BusInput { bus: String, port: String },
    Dca { dca: String },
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
        })
    }
}

/// The keying window's aim, as stored: one detector, named by the strip it runs
/// on and its own identifier.
///
/// Shaped like [`StoredConfigTarget`] rather than as one string, for the reason
/// that one is: a detector is named by what hosts it, and the host is a strip of
/// one kind or the other.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum StoredSidechainTarget {
    Port { port: String, plugin: String },
    Bus { bus: String, plugin: String },
}

impl StoredSidechainTarget {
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

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum StoredWindowKind {
    Mix,
    Rta,
    PortPlugins,
    BusPlugins,
    /// One effect of a chain, which is named by both ends: the host is in
    /// `view`, exactly as it is for the chain itself, and the effect in
    /// `plugin`.
    PortPlugin,
    BusPlugin,
    Routing,
    GraphInputs,
    GraphOutputs,
    Settings,
    Config,
    Sidechains,
    Dsp,
    Session,
    Rules,
    Inspector,
}

/// A routing window's filter, as stored.
///
/// Three optional fields rather than one identifier, because that is what the
/// filter is: the window is identified by what it shows, and it can be narrowed
/// on either side of the matrix as well as to a bus.
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct StoredFilter {
    #[serde(default, skip_serializing_if = "is_default")]
    from: Option<String>,
    #[serde(default, skip_serializing_if = "is_default")]
    to: Option<String>,
    #[serde(default, skip_serializing_if = "is_default")]
    bus: Option<String>,
}

impl StoredFilter {
    fn from_filter(filter: RoutingFilter) -> Self {
        Self {
            from: (!filter.from.is_empty()).then(|| filter.from.to_string()),
            to: (!filter.to.is_empty()).then(|| filter.to.to_string()),
            bus: filter.bus.map(|bus| bus.to_string()),
        }
    }

    /// An identifier that no longer parses is dropped rather than failing the
    /// load: the rest of the arrangement is worth more than one window whose
    /// filter cannot be read.
    fn into_filter(self) -> RoutingFilter {
        RoutingFilter {
            from: self.from.and_then(|id| id.parse().ok()).unwrap_or_default(),
            to: self.to.and_then(|id| id.parse().ok()).unwrap_or_default(),
            bus: self.bus.and_then(|id| id.parse().ok()),
        }
    }
}

/// One window, as stored under its own `window[0x…]` key.
///
/// This was an entry in a list inside the layout. It is a row of its own now,
/// which is the whole point of the change: what a window is, where it is and
/// what it is aimed at all move together, and moving one window is one write and
/// one announcement rather than a restatement of the workspace.
///
/// It carries no identifier of its own — the key it is stored under is the
/// identifier, so a payload cannot disagree with the row holding it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct StoredWindow {
    version: u32,
    kind: StoredWindowKind,
    /// Which mixer a mix window is showing. Not an identity any more — the
    /// window's key is — but still what it shows, so it is stored like the
    /// filters below it.
    #[serde(default, skip_serializing_if = "is_default")]
    view: Option<String>,
    /// Which effect of that host's chain an effect window is showing. The other
    /// half of its identity; `view` holds the host.
    #[serde(default, skip_serializing_if = "is_default")]
    plugin: Option<String>,
    /// Which part of the graph a routing window is showing.
    #[serde(default, skip_serializing_if = "is_default")]
    filter: Option<StoredFilter>,
    /// Which port a graph links window is showing, if it is showing one rather
    /// than the whole of its side.
    #[serde(default, skip_serializing_if = "is_default")]
    port: Option<String>,
    /// Whether a window that is opened by a press is open. The RTA's presence
    /// remains derived from whether any mixer strip has analysis enabled and
    /// the mixer is simply always there, so those two are the windows this says
    /// nothing about.
    #[serde(default, skip_serializing_if = "is_default")]
    open: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    floating: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    dock: DockSide,
    #[serde(default, skip_serializing_if = "is_default")]
    minimized: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    maximized: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    x: f64,
    #[serde(default, skip_serializing_if = "is_default")]
    y: f64,
    /// The box a floating window is given, which a docked one keeps for when it
    /// is pulled back out. **Written whatever it says**, unlike everything
    /// around it: what a window that has never been sized comes up at is its
    /// *kind's* size (`WindowKind::default_ui`), and an envelope has no way to
    /// say "the one for this kind" — absent would have to mean zero, and a
    /// window zero wide is one that cannot be found again.
    width: f64,
    height: f64,
    #[serde(default, skip_serializing_if = "is_default")]
    sized: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    dock_height: Option<f64>,
    #[serde(default, skip_serializing_if = "is_default")]
    dock_order: u32,
    #[serde(default, skip_serializing_if = "is_default")]
    z: u32,
    /// The effect a plugin window is editing. See [`WinUi::selected`].
    #[serde(default, skip_serializing_if = "is_default")]
    selected: Option<String>,
    /// Which of that effect's sections is being worked on, when it has any. See
    /// [`WinUi::section`].
    #[serde(default, skip_serializing_if = "is_default")]
    section: Option<StoredSection>,
    /// What an inspecting window has open. See [`WinUi::toggled`].
    ///
    /// Plain numbers rather than the strings the other identifiers are written
    /// as, because that is what a PipeWire global *is*: it prints as one
    /// everywhere else — `pw-dump`, the inspector's own rows — and a stored
    /// arrangement that can be read against those by eye is worth more than one
    /// spelled like the ids livemix hands out itself.
    #[serde(default, skip_serializing_if = "is_default")]
    toggled: Vec<u32>,
    #[serde(default, skip_serializing_if = "is_default")]
    expanded: Option<u32>,
    /// What the window is aimed at. Each of these belonged to the layout while
    /// "there is one of that window" was a fact about identity; see
    /// [`WinUi::settings_tab`].
    #[serde(default, skip_serializing_if = "is_default")]
    settings_tab: SettingsTab,
    #[serde(default, skip_serializing_if = "is_default")]
    config_target: Option<StoredConfigTarget>,
    #[serde(default, skip_serializing_if = "is_default")]
    session_target: Option<String>,
    #[serde(default, skip_serializing_if = "is_default")]
    sidechain_target: Option<StoredSidechainTarget>,
    #[serde(default, skip_serializing_if = "is_default")]
    dsp_view: DspView,
    #[serde(default, skip_serializing_if = "is_default")]
    rta_attack: Attack,
    #[serde(default, skip_serializing_if = "is_default")]
    rta_release: Release,
}

/// An equalizer's section, as stored.
///
/// A shape of its own rather than the [`Section`] it stands for, for the reason
/// [`StoredSidechainTarget`] is one: what is stored is a format this build has
/// to go on reading, and a band is named by a number that means nothing without
/// the word beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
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
    fn from_window(window: &Window) -> Self {
        let Window { kind, ui, open } = window;
        let (ui, open) = (ui.clone(), *open);

        let mut filter = None;
        let mut port = None;
        let mut plugin = None;

        let (kind, view) = match *kind {
            WindowKind::Mix(view) => (StoredWindowKind::Mix, Some(view.to_string())),
            WindowKind::Rta => (StoredWindowKind::Rta, None),
            WindowKind::Sidechains => (StoredWindowKind::Sidechains, None),
            WindowKind::Settings => (StoredWindowKind::Settings, None),
            WindowKind::Config => (StoredWindowKind::Config, None),
            WindowKind::Dsp => (StoredWindowKind::Dsp, None),
            WindowKind::Session => (StoredWindowKind::Session, None),
            WindowKind::Inspector => (StoredWindowKind::Inspector, None),
            WindowKind::Rules(rules) => {
                port = (!rules.port.is_empty()).then(|| rules.port.to_string());
                (StoredWindowKind::Rules, None)
            }
            WindowKind::Graph(graph) => {
                port = (!graph.port.is_empty()).then(|| graph.port.to_string());

                match graph.direction {
                    Direction::Input => (StoredWindowKind::GraphInputs, None),
                    Direction::Output => (StoredWindowKind::GraphOutputs, None),
                }
            }
            WindowKind::Routing(routing) => {
                filter = Some(StoredFilter::from_filter(routing));
                (StoredWindowKind::Routing, None)
            }
            WindowKind::Plugins(ChainHost::Port { id }) => {
                (StoredWindowKind::PortPlugins, Some(id.to_string()))
            }
            WindowKind::Plugins(ChainHost::Bus { id }) => {
                (StoredWindowKind::BusPlugins, Some(id.to_string()))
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
            open,
            floating: ui.floating,
            dock: ui.dock,
            minimized: ui.minimized,
            maximized: ui.maximized,
            x: ui.x,
            y: ui.y,
            width: ui.width,
            height: ui.height,
            sized: ui.sized,
            dock_height: ui.dock_height,
            dock_order: ui.dock_order,
            z: ui.z,
            selected: ui.selected.map(|plugin| plugin.to_string()),
            section: ui.section.map(StoredSection::from_section),
            toggled: ui.toggled.iter().map(|id| id.get()).collect(),
            expanded: ui.expanded.map(|id| id.get()),
            settings_tab: ui.settings_tab,
            config_target: ui.config_target.map(StoredConfigTarget::from_target),
            session_target: ui.session_target.map(|id| id.to_string()),
            sidechain_target: ui.sidechain_target.map(StoredSidechainTarget::from_target),
            dsp_view: ui.dsp_view,
            rta_attack: ui.rta_attack,
            rta_release: ui.rta_release,
        }
    }

    fn into_window(self) -> Option<Window> {
        if self.version != WINDOW_VERSION {
            return None;
        }

        let open = self.open;
        let id = match self.kind {
            // A stored mixer whose number does not parse is the default one,
            // which always exists, rather than a window that fails the load.
            StoredWindowKind::Mix => WindowKind::Mix(
                self.view
                    .as_deref()
                    .and_then(|id| id.parse().ok())
                    .unwrap_or(FIRST_VIEW),
            ),
            StoredWindowKind::Rta => WindowKind::Rta,
            StoredWindowKind::Sidechains => WindowKind::Sidechains,
            StoredWindowKind::Settings => WindowKind::Settings,
            StoredWindowKind::Config => WindowKind::Config,
            StoredWindowKind::Dsp => WindowKind::Dsp,
            StoredWindowKind::Session => WindowKind::Session,
            StoredWindowKind::Inspector => WindowKind::Inspector,
            StoredWindowKind::Rules => WindowKind::Rules(RulesFilter {
                port: self.port.and_then(|id| id.parse().ok()).unwrap_or_default(),
            }),
            // An identifier that no longer parses leaves the window showing the
            // whole side rather than failing the load; see `StoredFilter`.
            StoredWindowKind::GraphInputs => WindowKind::Graph(GraphFilter {
                direction: Direction::Input,
                port: self.port.and_then(|id| id.parse().ok()).unwrap_or_default(),
            }),
            StoredWindowKind::GraphOutputs => WindowKind::Graph(GraphFilter {
                direction: Direction::Output,
                port: self.port.and_then(|id| id.parse().ok()).unwrap_or_default(),
            }),
            StoredWindowKind::Routing => {
                WindowKind::Routing(self.filter.unwrap_or_default().into_filter())
            }
            StoredWindowKind::PortPlugins => {
                let id = self.view?.parse().ok()?;
                WindowKind::Plugins(ChainHost::Port { id })
            }
            StoredWindowKind::BusPlugins => {
                let id = self.view?.parse().ok()?;
                WindowKind::Plugins(ChainHost::Bus { id })
            }
            // Both halves or nothing: a window named after an effect with no
            // effect in its name is not a window this build can put anywhere.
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
            ui: contained(
                WinUi {
                    floating: self.floating,
                    dock: self.dock,
                    minimized: self.minimized,
                    maximized: self.maximized,
                    x: finite_or(self.x, default.x),
                    y: finite_or(self.y, default.y),
                    width: finite_or(self.width, default.width),
                    height: finite_or(self.height, default.height),
                    sized: self.sized,
                    dock_height: self.dock_height.filter(|height| height.is_finite()).map(
                        |height| height.clamp(MIN_DOCK_HEIGHT, viewport.1.max(MIN_DOCK_HEIGHT)),
                    ),
                    dock_order: self.dock_order,
                    z: self.z,
                    // An identifier that no longer parses is dropped rather than
                    // failing the load; see `StoredFilter::into_filter`. A
                    // selection naming an effect that has since been removed is
                    // no worse: the panel simply opens with nothing chosen.
                    selected: self.selected.and_then(|plugin| plugin.parse().ok()),
                    section: self.section.map(StoredSection::into_section),
                    toggled: self.toggled.into_iter().map(GlobalId::new).collect(),
                    expanded: self.expanded.map(GlobalId::new),
                    settings_tab: self.settings_tab,
                    config_target: self.config_target.and_then(StoredConfigTarget::into_target),
                    session_target: self.session_target.and_then(|id| id.parse().ok()),
                    sidechain_target: self
                        .sidechain_target
                        .and_then(StoredSidechainTarget::into_target),
                    dsp_view: self.dsp_view,
                    rta_attack: self.rta_attack,
                    rta_release: self.rta_release,
                },
                viewport,
            ),
            open,
        })
    }
}

/// The workspace as it is applied: every window it holds, and what belongs to
/// the room rather than to anything in it.
///
/// Assembled from a `layout` row and however many `window[0x…]` rows arrived
/// with it, rather than decoded from one payload. Its default is the surface as
/// it ships, which is what a session that has never been arranged shows and what
/// the reset button puts back.
#[derive(Debug, PartialEq)]
struct DecodedLayout {
    windows: HashMap<api::WindowId, Window>,
    /// The share of the viewport each side dock has, indexed by
    /// [`DockSide::width_index`].
    dock_widths: [f64; 2],
}

impl Default for DecodedLayout {
    fn default() -> Self {
        // One mixer, which is what a surface nobody has arranged yet should be.
        // It is a window like any other and can be closed; the status bar is
        // where another comes from.
        let mix = Window::opened(WindowKind::Mix(FIRST_VIEW));

        Self {
            windows: HashMap::from([(api::WindowId::new(1), mix)]),
            dock_widths: [DEFAULT_DOCK_PERCENT; 2],
        }
    }
}

/// What a drag was taken hold of by, which is what the window hangs from while
/// it is being dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DragFrom {
    /// The window's own titlebar, so the pointer keeps its place in the window.
    Titlebar,
    /// A tab in the centre's row. The window a tab names is usually *not* the
    /// one showing, so there is no panel of its own to take an offset from — and
    /// the tab is what was taken hold of, so it is what the window follows from.
    Tab,
}

/// An in-progress titlebar drag.
#[derive(Debug, Clone, Copy)]
struct Drag {
    id: api::WindowId,
    /// Pointer offset from the window's top-left when the drag began, so the
    /// window tracks the cursor without jumping.
    dx: f64,
    dy: f64,
    /// Pointer-down position, used to distinguish a click from a drag.
    start_x: f64,
    start_y: f64,
    /// A docked titlebar only pops out once the pointer actually moves.
    undock: bool,
    /// Whether this has become a drag rather than a press being held. What is
    /// shown *for* a drag — the centre's tabs standing out as a target — must not
    /// flash on every click of a titlebar, and a press that never moves is a
    /// click.
    moved: bool,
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
#[derive(Debug, Clone)]
struct Resize {
    id: api::WindowId,
    edges: ResizeEdges,
    start_x: f64,
    start_y: f64,
    start_ui: WinUi,
}

/// An in-progress drag of a side dock's inner edge.
#[derive(Debug, Clone, Copy)]
struct DockResize {
    side: DockSide,
    start_x: f64,
    /// The share of the viewport the dock had when the drag began, so the whole
    /// gesture is measured against one number rather than accumulating.
    start_percent: f64,
}

/// An in-progress drag of a docked window's bottom edge.
#[derive(Debug, Clone, Copy)]
struct DockHeightResize {
    id: api::WindowId,
    start_y: f64,
    start_height: f64,
}

const MIN_FLOATING_WIDTH: f64 = 352.0;
const MIN_FLOATING_HEIGHT: f64 = 192.0;
const MIN_DOCK_WIDTH: f64 = 320.0;
const MIN_DOCK_HEIGHT: f64 = 120.0;
const MIN_MAIN_WIDTH: f64 = 240.0;
const DRAG_THRESHOLD: f64 = 3.0;

/// `MouseEvent::button` for the middle button, which closes a tab.
const MIDDLE_BUTTON: i16 = 1;

/// The share of the viewport a side dock has before anyone drags it. An
/// explicit share from the outset rather than a dock sized by what it holds:
/// content sizing means opening a second panel moves the first one's edge, and
/// the surface beside it, for no reason the person opening it asked for.
const DEFAULT_DOCK_PERCENT: f64 = 20.0;

/// How far in from its edge the centre offers itself as a drop, and the floor
/// under a side dock's own strip. See [`DockSide::contains_pointer`].
const DOCK_EDGE: f64 = 36.0;

/// How far in from its edge a side dock that is holding nothing offers itself.
///
/// A dock is aimed at over the whole strip it occupies, which is right for one
/// that is on screen and wrong for one that is not: an empty dock occupies
/// nothing, and letting it go on claiming its stored share means a fifth of the
/// viewport that a centre window cannot be dragged across, reserved for a panel
/// that is not there. Its own edge is enough to aim at, and narrow enough that
/// the rest of the screen is free — a window is put *back* into an empty dock
/// deliberately, where crossing the middle of the screen is done constantly.
const EMPTY_DOCK_EDGE: f64 = 48.0;

/// The most of the viewport a window is given the first time it is popped out.
///
/// The size a window asks for is floored by the box the dock was giving it,
/// which is a real measurement of what its content is working with — but a
/// window in the centre was filling the workspace a moment ago, so that
/// measurement is the whole screen. Floating one at that size covers everything
/// it was pulled off, including the surface it would be aimed back at, and reads
/// as nothing having happened at all.
const FIRST_FLOAT_SHARE: f64 = 0.75;

#[inline]
fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value } else { fallback }
}

/// A side dock's share of the viewport after dragging its inner edge by `dx`.
///
/// A percentage rather than a pixel width because that is the invariant: the
/// dock is a share of the screen, and a share is what survives the browser
/// window being resized without anything here having to notice. The bounds are
/// still expressed in pixels, since what makes a dock too narrow to use is a
/// number of pixels and not a fraction of however wide the screen happens to
/// be.
///
/// The two sides are held apart: each has its own handle and its own number,
/// and dragging one says nothing about the other. What gives way is the centre.
fn resized_dock(side: DockSide, start_percent: f64, dx: f64, viewport_width: f64) -> f64 {
    let width = viewport_width.max(1.0);
    let maximum = ((width - MIN_MAIN_WIDTH) / width * 100.0).clamp(1.0, 100.0);
    let minimum = (MIN_DOCK_WIDTH / width * 100.0).min(maximum);

    // The left dock's handle is on its right edge and the right dock's on its
    // left, so the same drag grows one and shrinks the other.
    let moved = match side {
        DockSide::Left => dx,
        DockSide::Center | DockSide::Right => -dx,
    };

    (start_percent + moved / width * 100.0).clamp(minimum, maximum)
}

/// The height a docked window is drawn at, if it has one of its own.
///
/// Never in the centre. That dock exists to give what is in it the whole of the
/// room — it is where the mixer and the wide matrices go precisely because they
/// need every pixel of it — so a height there would only ever be a way of
/// having less. A height set while the window was in a side dock is kept rather
/// than discarded, so moving it back puts it back the way it was.
fn docked_height(ui: &WinUi) -> Option<f64> {
    if ui.floating || ui.dock == DockSide::Center {
        return None;
    }

    ui.dock_height
}

/// A docked window's height after dragging its bottom edge by `dy`. The dock
/// scrolls, so the only ceiling is the viewport it is drawn in.
fn resized_dock_height(start_height: f64, dy: f64, viewport_height: f64) -> f64 {
    let maximum = viewport_height.max(MIN_DOCK_HEIGHT);
    (start_height + dy).clamp(MIN_DOCK_HEIGHT, maximum)
}

/// Bring a floating window back inside the viewport.
///
/// A floating window is positioned against the viewport, and the titlebar is
/// the only thing that can move it, so a browser window narrowed under one
/// leaves it off the edge with no way back: not hidden, but permanently
/// unreachable. Applied on load and on every resize, so shrinking the window
/// gathers the floating panels in rather than losing them.
fn contained(mut ui: WinUi, viewport: (f64, f64)) -> WinUi {
    let (viewport_width, viewport_height) = viewport;
    let width = viewport_width.max(1.0);
    let height = viewport_height.max(1.0);

    ui.width = ui.width.clamp(MIN_FLOATING_WIDTH.min(width), width);
    ui.height = ui.height.clamp(MIN_FLOATING_HEIGHT.min(height), height);
    ui.x = ui.x.clamp(0.0, (width - ui.width).max(0.0));
    ui.y = ui.y.clamp(0.0, (height - ui.height).max(0.0));
    ui
}

/// Centre a window on the viewport at the size it asks for.
///
/// Popping out leaves a window where the dock had it otherwise, which is both
/// the wrong shape and still over the panel it was sharing the column with. The
/// middle of the screen is the one place that is neither, and it is where a
/// window that has just been asked for should be looked for.
fn centered(mut ui: WinUi, hint: (f64, f64), viewport: (f64, f64)) -> WinUi {
    // The hint is what the window asks for, capped rather than taken as given;
    // see `FIRST_FLOAT_SHARE`. A size that was set by hand is not a hint and is
    // never capped — it is the answer, and the window keeps it.
    if !ui.sized {
        ui.width = hint.0.min(viewport.0 * FIRST_FLOAT_SHARE);
        ui.height = hint.1.min(viewport.1 * FIRST_FLOAT_SHARE);
    }

    ui.floating = true;
    ui.minimized = false;

    let mut ui = contained(ui, viewport);
    ui.x = ((viewport.0 - ui.width) / 2.0).max(0.0);
    ui.y = ((viewport.1 - ui.height) / 2.0).max(0.0);
    ui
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

/// Whether this session has been arranged. Nothing else is in the row; see
/// [`StoredLayout`].
fn decode_layout(payload: &str) -> bool {
    serde_json::from_str::<StoredLayout>(payload)
        .is_ok_and(|layout| layout.version == LAYOUT_VERSION)
}

fn encode_layout() -> Result<String, serde_json::Error> {
    serde_json::to_string(&StoredLayout {
        version: LAYOUT_VERSION,
    })
}

/// One side dock's share of the viewport, as its own row.
///
/// A bare number rather than an envelope around one. It is a single value with
/// no shape to version — what could change about it is the *meaning* of the
/// number, and that already discards the whole arrangement through
/// [`LAYOUT_VERSION`], which is what happened when it stopped being a pixel
/// count. The `config` tables check `json_valid`, and a number is valid JSON.
fn encode_dock(percent: f64) -> Result<String, serde_json::Error> {
    serde_json::to_string(&finite_or(percent, DEFAULT_DOCK_PERCENT))
}

fn decode_dock(side: DockSide, payload: &str) -> Option<f64> {
    let percent = serde_json::from_str::<f64>(payload).ok()?;
    let percent = finite_or(percent, DEFAULT_DOCK_PERCENT);
    Some(resized_dock(side, percent, 0.0, viewport_size().0))
}

/// One window's row.
fn encode_window(window: &Window) -> Result<String, serde_json::Error> {
    serde_json::to_string(&StoredWindow::from_window(window))
}

fn decode_window(payload: &str) -> Option<Window> {
    serde_json::from_str::<StoredWindow>(payload)
        .ok()?
        .into_window()
}

/// Whether a window is on screen because something else says so, rather than
/// because it was opened.
///
/// Only the analyzer, which follows whether anything is being analyzed. The
/// mixer used to be here too, back when there was exactly one of it and it was
/// simply always on screen. Now that there are several and any of them can be
/// closed, which mixers are up is precisely what the workspace is for.
///
/// Such a window's `open` flag is written like any other window's, and simply
/// not read: what is stored is one window's own row, and a row with a hole in it
/// where every other row says something would be a shape to explain rather than
/// a fact to leave alone. [`WindowManager::present_windows`] is where the
/// question is actually answered.
fn derived_presence(kind: WindowKind) -> bool {
    matches!(kind, WindowKind::Rta)
}

/// Every window there is, by identifier. The manager's own map, and the shape
/// every helper below works on.
type Windows = HashMap<api::WindowId, Window>;

/// An identifier for a window that does not exist yet.
///
/// Random rather than one past the highest, because a session is looked at from
/// more than one screen: two browsers opening a window at the same moment would
/// otherwise pick the same number, and each would take the other's row for its
/// own. The browser's own generator rather than `rand`, which in a wasm build
/// means arranging a `getrandom` backend to arrive at the same numbers.
///
/// The empty identifier is never handed out, so `0x0` can go on meaning
/// "nothing" here as it does everywhere else. A collision with a window that
/// already exists is drawn again — at 64 bits it will not happen, and the loop
/// is cheaper than reasoning about what would happen if it did.
fn new_window_id(windows: &Windows) -> api::WindowId {
    loop {
        // Two draws: `Math.random` yields a double, whose mantissa is 53 bits.
        let hi = (js_sys::Math::random() * (1u64 << 32) as f64) as u64;
        let lo = (js_sys::Math::random() * (1u64 << 32) as f64) as u64;
        let id = api::WindowId::new((hi << 32) | lo);

        if !id.is_empty() && !windows.contains_key(&id) {
            return id;
        }
    }
}

/// Put `id` after every known window and compact existing z values so repeated
/// clicks cannot grow the CSS z-index without bound.
///
/// **Call [`WindowManager::raise`] rather than this.** Every window's row moves
/// here, and a caller that renumbers without marking them is one whose press is
/// undone by the next thing to read the stored layout back.
fn bring_to_front(windows: &mut Windows, id: api::WindowId) -> bool {
    let before = windows.clone();

    let Some(mut selected) = windows.remove(&id) else {
        return false;
    };

    let mut ordered = windows
        .iter()
        .map(|(&window_id, window)| (window_id, window.ui.z))
        .collect::<Vec<_>>();
    ordered.sort_by_key(|(window_id, z)| (*z, *window_id));

    for (z, (window_id, _)) in ordered.into_iter().enumerate() {
        if let Some(window) = windows.get_mut(&window_id) {
            window.ui.z = z as u32;
        }
    }

    selected.ui.z = windows.len() as u32;
    windows.insert(id, selected);

    *windows != before
}

/// Keep DOM order independent of stacking order. Docked windows do not overlap,
/// so moving a focused one in the DOM would put a different panel under the
/// pointer mid-click. Their explicit dock order changes only after a drop,
/// while floating windows use their inline `z-index`.
fn sort_for_render(windows: &mut [(api::WindowId, Window)]) {
    windows.sort_by_key(|(id, window)| (window.ui.dock_order, *id));
}

/// Put `id` at `index` in `side` and compact the order of every window
/// represented in that dock. `docked` must contain the other residents of that
/// dock in their current order.
fn order_in_dock(
    windows: &mut Windows,
    side: DockSide,
    mut docked: Vec<api::WindowId>,
    id: api::WindowId,
    index: usize,
) {
    docked.retain(|window_id| *window_id != id);
    let index = index.min(docked.len());
    docked.insert(index, id);

    for (dock_order, window_id) in docked.into_iter().enumerate() {
        let Some(window) = windows.get_mut(&window_id) else {
            continue;
        };

        window.ui.dock = side;
        window.ui.dock_order = dock_order as u32;
    }
}

/// Every window belonging to one dock, whatever it is doing on screen.
///
/// Used to say which rows a renumbering touched, which is why it asks the map
/// rather than what is drawn: a renumber writes every window in the dock, and
/// one left out is a row that disagrees with the others about its order.
fn docked_ids(windows: &Windows, side: DockSide) -> Vec<api::WindowId> {
    windows
        .iter()
        .filter(|(_, window)| window.ui.dock == side)
        .map(|(&id, _)| id)
        .collect()
}

/// Dock `id` at `index` in `side` and expand it there.
fn dock_window_at(
    windows: &mut Windows,
    side: DockSide,
    docked: Vec<api::WindowId>,
    id: api::WindowId,
    index: usize,
) {
    order_in_dock(windows, side, docked, id, index);

    if let Some(window) = windows.get_mut(&id) {
        window.ui.floating = false;
        window.ui.minimized = false;
    }
}

/// Select an insertion position from the midpoints of what is already in a
/// dock, which makes each half of a thing target the gap on that side.
///
/// The measurement is one-dimensional and the caller says which dimension: down
/// the panels for a dock that stacks them, across the tabs for the centre, which
/// is a row.
fn dock_insertion_index(pointer: f64, midpoints: &[f64]) -> usize {
    midpoints
        .iter()
        .position(|midpoint| pointer < *midpoint)
        .unwrap_or(midpoints.len())
}

fn resized(start: WinUi, edges: ResizeEdges, dx: f64, dy: f64, viewport: (f64, f64)) -> WinUi {
    let mut ui = start.clone();
    // From here the window's size is the user's answer, not the hint's, so a
    // later dock-and-pop-out cycle brings this box back rather than the one the
    // window would have asked for.
    ui.sized = true;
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
    /// Something this component reads moved.
    Changed,
    /// The browser window was resized, so a floating window may now be outside
    /// it.
    ViewportResized,
    SetOpenWindows(OpenWindows),
    SetMixView(MixView),
    /// Unlock or lock one mixing surface, from that mixer's own titlebar.
    SetEditing(MixViewId, bool),
    /// Show the settings, on the page describing whichever window asked.
    /// Persist which settings page is on show, so that everyone in the session
    /// is looking at the one that was picked.
    SetSettingsTab(SettingsTab),
    /// Remember which effect a host's plugin window is editing.
    SelectPlugin(ChainHost, Option<PluginId>),
    /// Remember which of that effect's sections it is showing.
    /// The window reporting it, rather than the host it belongs to: a chain and
    /// each of its effects are separate windows, and each remembers its own.
    SelectSection(WindowKind, Option<Section>),
    /// Remember what an inspecting window has open: which rows are toggled out
    /// of their default, and which node group has its links expanded.
    SetToggled(api::WindowId, Rc<BTreeSet<GlobalId>>),
    SetExpanded(api::WindowId, Option<GlobalId>),
    /// Remember which sidechain link the keying window is showing.
    SelectSidechain(Option<(ChainHost, PluginId)>),
    /// Replace one window with another, in its place. See [`Press::Retarget`].
    Retarget(WindowKind, WindowKind),
    /// Any press this manager makes on a window, forwarded as-is.
    Press(WindowKind, Press),
    /// Open or dismiss the confirmation for deleting what the edit window is
    /// aimed at.
    ArmRemove(bool),
    /// Delete what the edit window is aimed at, having been asked twice.
    RemoveTarget,
    /// A press that was handled by being ignored — a middle click on a tab,
    /// which must not become a drag.
    Nothing,
    /// Toggle a window between docked and floating.
    ///
    /// These name a window that is on screen, so they carry its identifier. Only
    /// a press arriving from *outside* names a window by what it shows, since
    /// nothing out there knows which window that is — resolving one to the other
    /// is [`WindowManager::find_or_create`].
    ToggleFloat(api::WindowId),
    /// Put a window above the other floating windows.
    Focus(api::WindowId),
    /// Fill the workspace with one window, or put it back where it was.
    ToggleMaximize(api::WindowId),
    /// Collapse a window into a title at its position in the dock.
    Minimize(api::WindowId),
    /// Expand a window from its title in the dock.
    Restore(api::WindowId),
    /// Persist the main analyzer's rising-bar speed.
    SetRtaAttack(Attack),
    /// Persist the main analyzer's falling-bar speed.
    SetRtaRelease(Release),
    /// Persist what stretch of its history the DSP chart is showing.
    SetDspView(DspView),
    /// Begin dragging a window from its titlebar or its tab. Docked windows pop
    /// out first.
    DragStart(api::WindowId, DragFrom, MouseEvent),
    /// Update the dragged window's position.
    DragMove(MouseEvent),
    /// Finish the current drag. `true` allows dropping into the active dock
    /// position; leaving the viewport passes `false`.
    DragEnd(bool),
    /// Begin resizing a floating window from an edge or corner.
    ResizeStart(api::WindowId, ResizeEdges, MouseEvent),
    /// Update the active resize.
    ResizeMove(MouseEvent),
    /// Finish the active resize.
    ResizeEnd,
    /// Begin resizing a side dock from its inner edge.
    DockResizeStart(DockSide, MouseEvent),
    /// Put the whole arrangement back to what it ships as.
    ResetLayout,
    /// Update the dock width during an edge drag.
    DockResizeMove(MouseEvent),
    /// Finish resizing the dock and persist its width.
    DockResizeEnd,
    /// Begin resizing a docked window from its bottom edge.
    DockHeightStart(api::WindowId, MouseEvent),
    /// Update the docked window's height during an edge drag.
    DockHeightMove(MouseEvent),
    /// Finish resizing a docked window and persist its height.
    DockHeightEnd,
    /// Close a window. For the RTA this disables analysis on every target,
    /// which is what makes the (auto-shown) window go away.
    Close(WindowKind),
    WebSocketError(ws::Error),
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
    pub(crate) solo: api::SoloConfig,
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

/// The listener on the browser window's own resize.
///
/// Held only so it outlives the registration; dropping it detaches the callback
/// from the closure the browser is holding.
struct ViewportListener {
    resize: Closure<dyn FnMut()>,
}

pub(crate) struct WindowManager {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// What this component watches. The strips because a window is titled after
    /// its host and the analyzer's presence is derived from them, and the
    /// settings because the layout is one of them.
    ///
    /// Held because dropping a listener is how you stop watching.
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    /// The edit window can be aimed at a DCA, so its title and whether it still
    /// has anything to show follow the DCAs as they do the other strips.
    _dcas: Listener<Change<api::DcaId>>,
    /// The session window is aimed the same way the edit window is, so its title
    /// and whether it still has anything to show follow the sessions.
    _sessions: Listener<()>,
    _config: Listener<Change<api::ConfigKey>>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    errors: ErrorSink,
    _errors_handle: ContextHandle<ErrorSink>,
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    /// Whether the mixer is unlocked, which its titlebar offers. Held here
    /// rather than inside the mixer because a window's chrome is drawn by the
    /// manager, and this is one of the buttons on it.
    view: MixView,
    _view_handle: ContextHandle<MixView>,
    /// Whether the edit window is asking whether to delete what it is aimed at.
    /// Never stored: a question in flight is not part of an arrangement.
    confirm_remove: bool,
    /// The button that question hangs off, measured to place the menu.
    remove_anchor: NodeRef,
    /// Held for as long as the manager is on screen; see [`ViewportListener`].
    viewport_listener: Option<ViewportListener>,
    /// Every window this session has, by identifier.
    ///
    /// The one place a window exists. It used to be keyed by what a window
    /// *showed*, which made two windows on the same thing impossible and made
    /// "there is one settings window" true by accident of the map rather than by
    /// intent. Both are decided by [`Self::find`] now.
    windows: Windows,
    /// DOM roots used to measure a window's docked box.
    window_refs: RefCell<HashMap<api::WindowId, NodeRef>>,
    /// The centre's tabs, used to measure where across the row a drop lands.
    tab_refs: RefCell<HashMap<api::WindowId, NodeRef>>,
    /// Callbacks handed down to window bodies, made once and reused.
    ///
    /// A `Callback` compares by pointer identity, so one built fresh in `view`
    /// is a prop that never equals its predecessor — and a child whose props
    /// "changed" re-renders. Built per render, focusing one window re-rendered
    /// the analyzer, the settings and every plugin editor on screen, none of
    /// which had been given anything new. Built once, an untouched window stays
    /// untouched.
    ///
    /// The plugin editors are keyed by host, since what their callback carries
    /// is which host it belongs to; the rest are one apiece.
    plugin_selects: RefCell<HashMap<ChainHost, Callback<Option<PluginId>>>>,
    /// The same, for the section beside the slot. Keyed by the *window* rather
    /// than by the host, because a chain and each of its effects are windows of
    /// their own and each remembers which section it was left on.
    plugin_sections: RefCell<HashMap<WindowKind, Callback<Option<Section>>>>,
    /// The same again, for what an inspecting window has open. Keyed by window
    /// rather than by host: there is one inspector, but a links window per part
    /// of the graph, and each has its own answer.
    window_toggled: RefCell<HashMap<api::WindowId, Callback<Rc<BTreeSet<GlobalId>>>>>,
    window_expanded: RefCell<HashMap<api::WindowId, Callback<Option<GlobalId>>>>,
    on_rta_attack: Callback<Attack>,
    on_rta_release: Callback<Release>,
    on_dsp_view: Callback<DspView>,
    on_settings_tab: Callback<SettingsTab>,
    on_reset_layout: Callback<()>,
    /// The tab strip itself, which is both how far down the centre's drop region
    /// reaches and whether there is a row to read a position across at all.
    tabs_ref: NodeRef,
    /// The workspace row, which is what a title drag is hit-tested against. The
    /// docks themselves are not: an empty one is not on screen, and it still has
    /// to be possible to aim at.
    row_ref: NodeRef,
    /// Each side dock's share of the viewport, indexed by
    /// [`DockSide::width_index`].
    dock_widths: [f64; 2],
    /// Last layout payload loaded or sent, to avoid replaying our own update.
    layout_payload: Option<String>,
    /// The payload last written or read for each window's row, so a report of
    /// our own write can be told from somebody else's and dropped.
    ///
    /// The same job the layout payload did for the whole arrangement, per
    /// window: a change is never reported back to the client that made it, but
    /// the *rows* are re-sent wholesale on a join, so a browser mid-drag has to
    /// be able to recognise its own.
    stored: RefCell<HashMap<api::WindowId, String>>,
    /// Windows whose row has moved and has yet to be written. A drop renumbers
    /// a whole dock, so one gesture can move several rows.
    dirty: RefCell<BTreeSet<api::WindowId>>,
    /// The current titlebar drag, if any.
    drag: Option<Drag>,
    /// Dock and insertion position offered during the current drag.
    dock_target: Option<(DockSide, usize)>,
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
    /// The current docked-height resize, if any.
    dock_height_resize: Option<DockHeightResize>,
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
    ///
    /// Marks the row as needing to be written as it hands it out, because every
    /// caller is about to change it and a change that is not written is a window
    /// that jumps back on the next reload. `None` for a window that does not
    /// exist, which callers reached through a press cannot be.
    fn ui_mut(&mut self, id: api::WindowId) -> Option<&mut WinUi> {
        let window = self.windows.get_mut(&id)?;
        self.dirty.borrow_mut().insert(id);
        Some(&mut window.ui)
    }

    /// What the window showing `kind` is aimed at, if there is one.
    ///
    /// The aims are read from the window that holds them rather than from a
    /// field of the manager. There is still exactly one of each of these
    /// windows, but that is now a rule [`Self::find`] keeps rather than a
    /// property of how they are stored.
    fn aim_of<T>(&self, kind: WindowKind, get: impl FnOnce(&WinUi) -> Option<T>) -> Option<T> {
        get(&self.windows.get(&self.find(kind)?)?.ui)
    }

    /// Put a window's placement back, having worked on a copy of it.
    fn set_ui(&mut self, id: api::WindowId, ui: WinUi) {
        if let Some(window) = self.windows.get_mut(&id) {
            window.ui = ui;
            self.dirty.borrow_mut().insert(id);
        }
    }

    /// The window showing `kind`, if there is one.
    ///
    /// **This is where every "there is one of that window" rule now lives.**
    /// Identity used to say it: a map keyed by what a window showed could not
    /// hold two settings windows, so the invariant held whether or not anybody
    /// meant it. A window is a number now, so the rule has to be *kept* — by
    /// looking for a window already showing this before making another.
    ///
    /// Closed windows count. A record is kept when a window is closed so that
    /// reopening puts it back where it was left, and a press that found nothing
    /// would leave that record behind and open a second window on top of it.
    ///
    /// The lowest identifier wins where somehow there are two, so the answer
    /// does not depend on the order a `HashMap` happens to iterate in.
    fn find(&self, kind: WindowKind) -> Option<api::WindowId> {
        self.windows
            .iter()
            .filter(|(_, window)| window.kind == kind)
            .map(|(&id, _)| id)
            .min()
    }

    /// The window showing `kind`, making one if there is none.
    ///
    /// The other half of [`Self::find`]: everything outside this manager asks
    /// for a window by naming what it wants to see, and this is what turns that
    /// into a window that exists.
    fn find_or_create(&mut self, kind: WindowKind) -> api::WindowId {
        if let Some(id) = self.find(kind) {
            return id;
        }

        let id = new_window_id(&self.windows);
        self.windows.insert(id, Window::new(kind));
        id
    }

    fn window_ref(&self, id: api::WindowId) -> NodeRef {
        self.window_refs.borrow_mut().entry(id).or_default().clone()
    }

    fn tab_ref(&self, id: api::WindowId) -> NodeRef {
        self.tab_refs.borrow_mut().entry(id).or_default().clone()
    }

    /// One host's plugin editor's selection callback, made once. Memoised the
    /// same way the node refs are, and for the same reason: what a render hands
    /// down has to be the same thing it handed down last time, or the child
    /// reads it as news. See `plugin_selects`.
    fn plugin_select(&self, ctx: &Context<Self>, host: ChainHost) -> Callback<Option<PluginId>> {
        self.plugin_selects
            .borrow_mut()
            .entry(host)
            .or_insert_with(|| {
                ctx.link()
                    .callback(move |plugin| Msg::SelectPlugin(host, plugin))
            })
            .clone()
    }

    /// The same for the section that editor is showing. See
    /// [`Self::plugin_select`].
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

    fn window_expanded(
        &self,
        ctx: &Context<Self>,
        id: api::WindowId,
    ) -> Callback<Option<GlobalId>> {
        self.window_expanded
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| {
                ctx.link()
                    .callback(move |expanded| Msg::SetExpanded(id, expanded))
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
        // Nothing is here unconditionally. The mixer used to be, and while it
        // was, closing the last one did nothing whatsoever: the close button
        // took it out of the open set and this put it straight back. A mixer is
        // opened by a press like everything else — from the status bar — and the
        // analyzer is derived from whether anything is being analyzed.
        let mut present = self
            .windows
            .iter()
            .filter(|(_, window)| {
                // The analyzer's presence is not a matter of having been
                // opened: it follows whether anything is being analyzed.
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

    /// Windows currently represented in one dock, optionally omitting the
    /// window being dragged. A minimized floating window lives here until it is
    /// restored to its saved floating geometry.
    fn docked_window_ids(
        &self,
        side: DockSide,
        exclude: Option<api::WindowId>,
    ) -> Vec<api::WindowId> {
        self.present_windows()
            .into_iter()
            .filter_map(|(id, Window { ui, .. })| {
                // The same three buckets `view` sorts them into, and it has to
                // stay the same three: a window that is drawn somewhere else
                // still remembers the dock it belongs to, so asking only where
                // it belongs counts a maximized panel as filling a dock that is
                // standing empty on screen — which is a dock that goes on
                // claiming its whole strip against a drag aimed past it.
                //
                // Minimized is the exception in both places. A minimized window
                // is in its dock; being in the dock as a title is what
                // minimizing is.
                let docked = ui.minimized || !(ui.maximized || ui.floating);
                (docked && ui.dock == side && Some(id) != exclude).then_some(id)
            })
            .collect()
    }

    /// Whether this dock is standing on screen holding the room the window being
    /// dragged came out of, rather than anything it can see.
    ///
    /// `undock` is what says the window was in a dock when the drag began: one
    /// that was already floating leaves no gap behind it, and reserving the dock
    /// it remembers would open a gap that was not there.
    fn dock_reserved(&self, side: DockSide) -> bool {
        self.drag
            .is_some_and(|drag| drag.undock && self.ui(drag.id).dock == side)
    }

    /// Return the dock and insertion position under the viewport point, if any.
    fn dock_target_at(&self, dragged: api::WindowId, x: f64, y: f64) -> Option<(DockSide, usize)> {
        let row = self.row_ref.cast::<HtmlElement>()?;
        let rect = row.get_bounding_client_rect();

        // The centre's tab strip, when it has one. It answers two questions at
        // once — how far down the centre's drop region reaches, and whether
        // there is a row to read a position across — so it is measured here and
        // its presence is what the rest of this reads "tabbed" off. That is the
        // arrangement actually on screen rather than a second statement of the
        // condition that put it there.
        let tabs = self
            .tabs_ref
            .cast::<HtmlElement>()
            .map(|el| el.get_bounding_client_rect())
            // A ref outlives the element it was set on, and a node that has been
            // taken out of the document measures zero. Taking up room is what
            // says the strip is still there to be aimed at.
            .filter(|tabs| tabs.height() > 0.0);

        let side = DockSide::HIT_ORDER.into_iter().find(|side| {
            // A side dock holding something is aimed at over the whole strip it
            // occupies; the centre only over an edge, which is what leaves the
            // middle of the screen free to drag through. Never less than
            // `DOCK_EDGE`, so a dock dragged down to nothing can still be
            // dropped into.
            //
            // A side dock with nothing on screen in it claims only its edge; see
            // `EMPTY_DOCK_EDGE`. A dock holding the room the dragged window came
            // out of is on screen and claims its whole strip, the same as one
            // holding a panel — a gap that can be seen and not aimed at would be
            // worse than no gap at all.
            //
            // A tabbed centre reaches down past its tabs instead: the whole row
            // is the target, and which tab a drop lands beside is said by the
            // ghost tab rather than by having to hit a band above them.
            let near = match side.width_index() {
                Some(_)
                    if self.docked_window_ids(*side, Some(dragged)).is_empty()
                        && !self.dock_reserved(*side) =>
                {
                    EMPTY_DOCK_EDGE
                }
                Some(index) => (rect.width() * self.dock_widths[index] / 100.0).max(DOCK_EDGE),
                None => tabs.as_ref().map_or(DOCK_EDGE, |tabs| {
                    (tabs.bottom() - rect.top()).max(DOCK_EDGE)
                }),
            };

            side.contains_pointer(&rect, x, y, near, DOCK_EDGE)
        })?;

        // In the same order as the tabs and panels are rendered, and without the
        // window being dragged, which is exactly what is on screen to drop
        // between while a drag is in progress.
        let ids = self.docked_window_ids(side, Some(dragged));

        // A tabbed centre is a row, so the position is read across it. Reading
        // it down the panels would be reading it against the one window showing,
        // which is a whole dock's worth of height and says nothing about where
        // in a row of tabs the drop goes.
        let index = if side == DockSide::Center && tabs.is_some() {
            let midpoints = ids
                .into_iter()
                .filter_map(|id| {
                    self.tab_ref(id).cast::<HtmlElement>().map(|tab| {
                        let rect = tab.get_bounding_client_rect();
                        rect.left() + rect.width() / 2.0
                    })
                })
                .collect::<Vec<_>>();

            dock_insertion_index(x, &midpoints)
        } else {
            let midpoints = ids
                .into_iter()
                .filter_map(|id| {
                    self.window_ref(id).cast::<HtmlElement>().map(|window| {
                        let rect = window.get_bounding_client_rect();
                        rect.top() + rect.height() / 2.0
                    })
                })
                .collect::<Vec<_>>();

            dock_insertion_index(y, &midpoints)
        };

        Some((side, index))
    }

    /// The size a window asks for when it is popped out.
    ///
    /// Its own default, floored by the box the dock is currently giving it: the
    /// docked box is a real measurement of what the content is working with, so
    /// a panel that has been given room in the dock keeps it, but only ever as a
    /// floor — the dock decides that width and clips that height, so it is not
    /// an answer on its own.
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
        centered(ui, self.float_size_hint(id), viewport_size())
    }

    /// Give a previously untouched docked window an entry of its own before
    /// another interaction (focus or minimize) makes it a persisted one.
    ///
    /// Nothing to do now: a window *is* its entry, so one that can be named
    /// already has one. Kept as the one place that says so, since the callers
    /// are asking a real question — whether this window is known — and the
    /// answer moving from "sometimes" to "always" is the change rather than an
    /// accident.
    fn remember_docked_geometry(&mut self, _: api::WindowId) -> bool {
        false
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

            let contained = contained(window.ui.clone(), viewport);

            if contained != window.ui {
                window.ui = contained;
                moved = true;
                self.dirty.borrow_mut().insert(id);
            }
        }

        moved
    }

    fn apply_layout(&mut self, layout: DecodedLayout) {
        self.windows = layout.windows;
        self.dock_widths = layout.dock_widths;
        self.publish_open();
    }

    /// Read the workspace back out of the session's settings.
    ///
    /// Assembled from however many rows arrived rather than decoded from one
    /// payload: the `layout` row is the room, and every `window[0x…]` row beside
    /// it is one window in it.
    fn load_layout(&mut self) {
        let (layout, windows, docks) = {
            let configs = self.global.session_configs().borrow();

            let layout = configs.get(&LAYOUT_KEY).cloned();

            let windows = configs
                .iter()
                .filter_map(|(key, payload)| Some((api::window_of(key)?, payload.clone())))
                .collect::<Vec<_>>();

            let docks = configs
                .iter()
                .filter_map(|(key, payload)| Some((api::dock_of(key)?, payload.clone())))
                .collect::<Vec<_>>();

            (layout, windows, docks)
        };

        // Nothing at all is the surface being told nothing, not being told to
        // put itself away. Everything a session is showing is dropped on a
        // reconnect and re-announced behind it, and a session that has never
        // been arranged has no rows to announce, so an absence is never an
        // answer: acting on one closes whatever is open on no evidence. Putting
        // the surface back to what livemix ships is a session *change*, and
        // `changed` is where that is seen.
        let Some(layout) = layout else {
            self.stored.borrow_mut().clear();
            self.layout_payload = None;
            return;
        };

        let mut next = HashMap::new();
        let mut stored = HashMap::new();
        let mut by_kind = HashMap::new();
        let mut duplicates = Vec::new();

        // Sorted, so which of two rows showing the same thing is kept does not
        // depend on the order a `HashMap` happens to iterate in — the same
        // reason `find` answers the lowest identifier.
        let mut windows = windows;
        windows.sort_by_key(|(id, _)| *id);

        for (id, payload) in windows {
            // A row this build cannot read is dropped rather than failing the
            // whole workspace, which is the point of a row per window: one
            // window livemix has no name for costs that window and not the
            // arrangement around it.
            let Some(window) = decode_window(&payload) else {
                continue;
            };

            // The same invariant `find` keeps, kept against what arrives rather
            // than against what this browser does. Two windows showing the same
            // thing is exactly what identity used to make impossible, and a
            // press cannot produce one — but two browsers pressing at the same
            // moment each mint an identifier, and both rows are written. The
            // second is dropped here rather than drawn, because a workspace with
            // two identical panels in it is not something either of them asked
            // for.
            if let Some(&first) = by_kind.get(&window.kind) {
                duplicates.push((id, first));
                continue;
            }

            by_kind.insert(window.kind, id);
            next.insert(id, window);
            stored.insert(id, payload);
        }

        // Forgotten rather than merely ignored: left behind, the row is read
        // again on the next join and the duplicate comes back.
        for (id, first) in duplicates {
            tracing::debug!(
                ?id,
                ?first,
                "dropping a second window showing the same thing"
            );
            self.stored.borrow_mut().remove(&id);
            self.global.remove_config(api::window_key(id), LAYOUT_SCOPE);
        }

        // A version this build does not read discards the arrangement, exactly
        // as it did when the whole of it was one payload: what a version says is
        // that the rows beside it mean something else.
        if !decode_layout(&layout) {
            return;
        }

        for (side, payload) in docks {
            let Some(side) = DockSide::from_field(side) else {
                continue;
            };

            // Not the side under the hand. A seam is dragged before it is
            // written — the row still says where it was when the drag started —
            // so applying it here puts the seam back and the next pointer event
            // moves it out again, which is a dock that shudders for as long as
            // it is being resized.
            if self.dock_resize.map(|resize| resize.side) == Some(side) {
                continue;
            }

            let Some(percent) = decode_dock(side, &payload) else {
                continue;
            };

            let Some(index) = side.width_index() else {
                continue;
            };

            self.dock_widths[index] = percent;
        }

        // What this browser has changed and not yet written wins over what is
        // arriving, exactly as a fader mid-drag wins over a report of where it
        // was: a gesture moves faster than it can be written, so every row that
        // arrives during one states the arrangement from *before* it. Applied,
        // the window snaps back to where the drag started and the next pointer
        // event moves it out again — which is what resizing a window looked
        // like, and it is the same correction the model makes by dropping a
        // report of its own edit. The row is written when the gesture ends, and
        // that write is what settles it.
        for id in self.dirty.borrow().iter().copied() {
            let Some(window) = self.windows.get(&id) else {
                continue;
            };

            next.insert(id, window.clone());
        }

        // Every row this browser wrote comes back byte for byte, so what is left
        // after taking those out is what somebody else moved. Applying our own
        // would drag a window backwards by a round trip on every drag.
        let mine = self.stored.borrow();
        let changed = next.iter().any(|(id, window)| {
            mine.get(id) != stored.get(id) || self.windows.get(id) != Some(window)
        }) || self.windows.keys().any(|id| !next.contains_key(id));
        drop(mine);

        if changed {
            self.windows = next;
            self.publish_open();
        }

        *self.stored.borrow_mut() = stored;
        self.layout_payload = Some(layout);
    }

    /// Forget every closed window whose subject is gone.
    ///
    /// A closed window keeps its record so that reopening puts it back where it
    /// was left. That is worth having for the windows somebody will open again —
    /// the settings, the analyzer — and is a leak for the ones named after
    /// something in the model: a plugin editor per port ever opened, a links
    /// window per port ever narrowed to. Those accumulate for the life of the
    /// session and can never be reopened, because there is nothing left to press.
    ///
    /// Only *closed* ones. A window still on screen showing something that has
    /// just been removed is closed by whoever noticed, which is a different act
    /// with a different answer — see `close_plugin_window`.
    fn prune(&mut self) -> bool {
        let ports = self.global.ports().borrow();
        let buses = self.global.buses().borrow();

        let gone = self
            .windows
            .iter()
            .filter(|(_, window)| !window.open)
            .filter(|(_, window)| match window.kind {
                WindowKind::Plugins(ChainHost::Port { id }) => ports.get(&id).is_none(),
                WindowKind::Plugins(ChainHost::Bus { id }) => buses.get(&id).is_none(),
                // An effect window outlives neither its host nor the effect
                // itself. Both are checked, because a chain can lose one slot
                // with the strip still there — and a closed window naming an
                // effect that is gone can never be opened again, which is what
                // this whole pass is about.
                WindowKind::Plugin(host, plugin) => {
                    let hosted = match host {
                        ChainHost::Port { id } => ports.get(&id).is_some(),
                        ChainHost::Bus { id } => buses.get(&id).is_some(),
                    };

                    !hosted
                        || !self
                            .global
                            .plugins()
                            .borrow()
                            .chain(host)
                            .iter()
                            .any(|p| p.id == plugin)
                }
                WindowKind::Graph(graph) => {
                    !graph.port.is_empty() && ports.get(&graph.port).is_none()
                }
                WindowKind::Rules(rules) => {
                    !rules.port.is_empty() && ports.get(&rules.port).is_none()
                }
                WindowKind::Routing(filter) => {
                    filter.bus.is_some_and(|bus| buses.get(&bus).is_none())
                }
                _ => false,
            })
            .map(|(&id, _)| id)
            .collect::<Vec<_>>();

        drop(ports);
        drop(buses);

        if gone.is_empty() {
            return false;
        }

        for id in gone {
            self.windows.remove(&id);
            self.stored.borrow_mut().remove(&id);
            self.global.remove_config(api::window_key(id), LAYOUT_SCOPE);
        }

        true
    }

    /// Tell the app which kinds of window are open, which is what everything
    /// outside this manager reads.
    ///
    /// Derived rather than stored: what is open is a fact about the windows that
    /// exist, and the manager is the only thing that holds those now.
    fn publish_open(&self) {
        let open = self
            .windows
            .values()
            .filter(|window| window.open)
            .map(|window| window.kind)
            .collect::<BTreeSet<_>>();

        self.open_windows.set_open(open);
    }

    /// Write one window's row, and nothing else.
    ///
    /// This is the whole point of the change. Moving a window used to re-encode
    /// every window in the session and send the lot, so a drag was a stream of
    /// payloads restating the arrangement of everything on screen, and every
    /// other browser was handed all of it to apply. Now a drag writes the row of
    /// the window being dragged.
    fn persist_window(&mut self, id: api::WindowId) {
        let Some(window) = self.windows.get(&id) else {
            // Nothing left to write. The row is left where it is rather than
            // deleted: a window is closed by flag so that reopening puts it back
            // where it was left, and what removes a row is `prune`.
            return;
        };

        let payload = match encode_window(window) {
            Ok(payload) => payload,
            Err(error) => {
                self.errors.emit(Error::new(Message::SavingLayout, error));
                return;
            }
        };

        if self.stored.borrow().get(&id) == Some(&payload) {
            return;
        }

        self.stored.borrow_mut().insert(id, payload.clone());
        self.global
            .set_config(api::window_key(id), payload, LAYOUT_SCOPE);
    }

    /// Write every window whose row has moved since it was last written.
    ///
    /// A drag moves one window, but a *drop* renumbers the dock it landed in, so
    /// there is more than one row to write and no single one of them is the
    /// edit. Each is still its own row: what this avoids is one payload standing
    /// for all of them.
    fn persist_dirty(&mut self) {
        let dirty = std::mem::take(&mut *self.dirty.borrow_mut());

        if dirty.is_empty() {
            return;
        }

        // Arranging anything at all is what makes a session arranged, and the
        // `layout` row is what says so — a session with window rows and no
        // layout row reads as one nobody has touched, and comes back showing
        // what livemix ships instead of what it was left showing. It writes
        // once: the payload is compared before it is sent.
        self.persist_layout();

        for id in dirty {
            self.persist_window(id);
        }
    }

    /// Where a window lands the first time it is opened.
    ///
    /// The kind's own answer, except for the one window whose dock is not a fact
    /// about its kind: a mixer given over to a bus's or a DCA's sends is not the
    /// surface, it is a panel *beside* it, and opening it in the centre would
    /// put it in the tabs with the mixer it was opened from — one behind the
    /// other, which is exactly the two-things-at-once this replaced a section
    /// with. The left dock, so it reads into the surface from the side the
    /// signal comes in on.
    ///
    /// Asked of the view rather than stored on the window, because the view is
    /// what says a mixer is a sends mixer, and a second place saying so is a
    /// second place to disagree.
    fn dock_for(&self, kind: WindowKind) -> DockSide {
        if let WindowKind::Mix(view) = kind
            && self.view.feeding(view).is_some()
        {
            return DockSide::Left;
        }

        kind.default_dock()
    }

    /// Put a window at the front, marking every row the renumbering moved.
    ///
    /// **The only way to raise a window.** [`bring_to_front`] renumbers every
    /// `z` there is, so a raise is a change to *every* row rather than to one —
    /// and a change that is not marked is one `load_layout` cannot tell from a
    /// stale copy of itself. It resolves that in favour of what is stored, so
    /// the window comes forward and drops back the moment anything else happens
    /// on the socket: an unmarked raise does not read as "not saved", it reads
    /// as the press being ignored.
    ///
    /// This is the same job [`Self::ui_mut`] does by marking as it hands a
    /// placement out, and the reason a bare `bring_to_front` is not called
    /// anywhere any more: it mutates the map behind the manager's back, which
    /// is exactly what that marking exists to make impossible.
    fn raise(&mut self, id: api::WindowId) -> bool {
        if !bring_to_front(&mut self.windows, id) {
            return false;
        }

        self.dirty_all();
        true
    }

    /// Mark every window as needing its row written.
    fn dirty_all(&mut self) {
        let ids = self.windows.keys().copied().collect::<Vec<_>>();
        self.dirty.borrow_mut().extend(ids);
    }

    fn persist_layout(&mut self) {
        let payload = match encode_layout() {
            Ok(payload) => payload,
            Err(error) => {
                self.errors.emit(Error::new(Message::SavingLayout, error));
                return;
            }
        };

        if self.layout_payload.as_deref() == Some(payload.as_str()) {
            return;
        }

        self.layout_payload = Some(payload.clone());
        self.global.set_config(LAYOUT_KEY, payload, LAYOUT_SCOPE);
    }

    /// Write one side dock's share, and only that side's.
    ///
    /// A resize is a drag: it writes as fast as the pointer moves. Packed with
    /// the other side, every frame of it restated a number nothing had touched
    /// and handed both to every other screen; alone, the frame says the one
    /// thing that changed.
    fn persist_dock(&mut self, side: DockSide) {
        let (Some(field), Some(index)) = (side.field(), side.width_index()) else {
            return;
        };

        let payload = match encode_dock(self.dock_widths[index]) {
            Ok(payload) => payload,
            Err(error) => {
                self.errors.emit(Error::new(Message::SavingLayout, error));
                return;
            }
        };

        // Arranging anything is what makes a session arranged; see
        // `persist_dirty`.
        self.persist_layout();

        self.global
            .set_config(api::dock_key(field), payload, LAYOUT_SCOPE);
    }

    /// Render one window (docked or floating) with its chrome and body.
    ///
    /// Both the identifier and what it shows: the chrome acts on the window and
    /// so names it by identifier, while the body is chosen by what the window is
    /// showing. Keeping the two apart is the whole change — a window used to be
    /// nothing but the second.
    fn render_window(&self, ctx: &Context<Self>, id: api::WindowId, window: &Window) -> Html {
        let link = ctx.link();
        let Window { kind, ui, .. } = window;
        let (kind, ui) = (*kind, ui.clone());

        let on_toggle_float = link.callback(move |_| Msg::ToggleFloat(id));
        let on_focus = link.callback(move |_: MouseEvent| Msg::Focus(id));
        let on_minimize = link.callback(move |_| Msg::Minimize(id));
        let on_maximize = link.callback(move |_| Msg::ToggleMaximize(id));
        let on_close = link.callback(move |_| Msg::Close(kind));
        let on_drag_start =
            link.callback(move |e: MouseEvent| Msg::DragStart(id, DragFrom::Titlebar, e));

        let body = match kind {
            WindowKind::Mix(view) => html! {
                <Mix
                    {view}
                    ready={ctx.props().ready}
                    onwebsocketerror={ctx.props().onwebsocketerror.clone()}
                />
            },
            WindowKind::Sidechains => html! {
                <SidechainsWindow
                    ready={ctx.props().ready}
                    focus={ui.sidechain_target}
                    onselect={link.callback(Msg::SelectSidechain)}
                />
            },
            WindowKind::Routing(filter) => html! {
                <Routing
                    ready={ctx.props().ready}
                    filter_from={filter.from}
                    filter_to={filter.to}
                    filter_bus={filter.bus}
                    onwebsocketerror={ctx.props().onwebsocketerror.clone()}
                />
            },
            WindowKind::Graph(graph) => html! {
                <GraphLinks
                    ready={ctx.props().ready}
                    direction={graph.direction}
                    filter_port={graph.port}
                    expanded={ui.expanded}
                    onexpand={self.window_expanded(ctx, id)}
                    onwebsocketerror={ctx.props().onwebsocketerror.clone()}
                />
            },
            // Every callback below is cloned rather than made: see
            // `plugin_selects` for what building one here costs.
            WindowKind::Rta => html! {
                <Rta
                    attack={Some(ui.rta_attack)}
                    release={Some(ui.rta_release)}
                    onattack={self.on_rta_attack.clone()}
                    onrelease={self.on_rta_release.clone()}
                />
            },
            WindowKind::Settings => html! {
                <Settings
                    tab={ui.settings_tab}
                    meters={ctx.props().meters}
                    graph={ctx.props().graph}
                    solo={ctx.props().solo}
                    session={ctx.props().session}
                    ontab={self.on_settings_tab.clone()}
                    onresetlayout={self.on_reset_layout.clone()}
                />
            },
            WindowKind::Plugins(host) => {
                // Which slot the rail marks. Written here as well as read,
                // because a press on a slot both opens that effect's window and
                // says which of the rail's slots is the one being worked on.
                let focus = ui.selected;
                let section = ui.section;
                let onselect = self.plugin_select(ctx, host);
                let onsection = self.plugin_section(ctx, WindowKind::Plugins(host));
                html! {
                    <Plugins mode={PluginsMode::Chain} {host} {focus} {section} {onselect} {onsection} />
                }
            }
            // The same component, showing the other half of itself. One file,
            // because both halves are about one host's chain and read the same
            // model through the same context — and because what a slot is is
            // decided in one place whether it is being pointed at or turned.
            //
            // The effect is the window's identity, so it is handed down rather
            // than remembered: there is nothing for `onselect` to report back.
            WindowKind::Plugin(host, plugin) => {
                let section = ui.section;
                let onsection = self.plugin_section(ctx, WindowKind::Plugin(host, plugin));
                html! {
                    <Plugins
                        mode={PluginsMode::Editor}
                        {host}
                        focus={Some(plugin)}
                        {section}
                        {onsection}
                    />
                }
            }
            // One window aimed at one strip at a time. It can be open with
            // nothing to show — the layout puts it back before anything has
            // been pressed, and whatever it was aimed at may since have been
            // removed — so it says so rather than rendering a form over
            // nothing.
            WindowKind::Config => match self.config_aim() {
                Some(target) => {
                    html! { <Config {target} /> }
                }
                None => html! {
                    <p class="config-empty">{self.l10n.text("config-empty")}</p>
                },
            },
            WindowKind::Dsp => html! {
                <Dsp view={ui.dsp_view} onview={self.on_dsp_view.clone()} />
            },
            WindowKind::Rules(rules) => html! { <Rules filter_port={rules.port} /> },
            WindowKind::Inspector => {
                let toggled = Rc::new(ui.toggled.clone());
                let ontoggle = self.window_toggled(ctx, id);

                html! {
                    <Inspector
                        reveal={self.open_windows.inspecting()}
                        {toggled}
                        {ontoggle}
                    />
                }
            }
            // Aimed at one session at a time, and empty for the same reasons the
            // edit window is: the layout puts it back before anything has been
            // pressed, and the session it was naming can be removed under it.
            WindowKind::Session => match self.session_aim() {
                Some(session_id) => html! { <SessionConfig {session_id} /> },
                None => html! {
                    <p class="config-empty">{self.l10n.text("session-empty")}</p>
                },
            },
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

        // A docked window is only ever given a height: its width is the dock's
        // to decide, so there is one edge to drag and it is the bottom one. The
        // centre has no such edge — see `docked_height`.
        let dock_height_handle = (!ui.floating && ui.dock != DockSide::Center).then(|| {
            let onmousedown = link.callback(move |e: MouseEvent| Msg::DockHeightStart(id, e));

            html! {
                <div
                    class="window-resize-handle window-resize-south"
                    title={self.l10n.text("window-resize-height")}
                    {onmousedown}
                />
            }
        });

        let dragging = self.drag.is_some_and(|drag| drag.id == id) && ui.floating;

        let (class, style) = if ui.maximized {
            (classes!("window", "window-maximized"), None)
        } else if ui.floating {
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
            )
        } else {
            // Without a height of its own a docked window fills the dock, or
            // shares it with its neighbours; with one it keeps it and the dock
            // scrolls.
            (
                classes!("window"),
                docked_height(&ui)
                    .map(|height| format!("flex: 0 0 {height}px; height: {height}px;")),
            )
        };

        // The dock is the top corner of the screen, so docking is a move up and
        // out to it and popping out is a move down into the middle of the
        // workspace. The arrow says which of the two the press does.
        let toggle_icon = if ui.floating {
            "icon arrow-up-right"
        } else {
            "icon arrow-down-left"
        };
        let toggle_title = self.l10n.text(if ui.floating {
            "window-dock"
        } else {
            "window-float"
        });

        let close = kind.closable().then(|| {
            html! {
                <span class="window-btn" title={self.l10n.text("window-close")} onclick={on_close}>
                    <span class="icon x-mark" />
                </span>
            }
        });

        html! {
            // `data-window` is what the browser tests read to say which windows
            // are up; see `crate::e2e`. It names what the window *shows* rather
            // than the identifier it now carries, because that is the question
            // being asked of it — a test looking for the settings wants the
            // settings, whichever window happens to be holding them.
            //
            // The vdom key is the identifier, which is what has to be stable
            // across renders: keying on what a window shows would reconcile a
            // window against a different one the moment two showed the same
            // thing.
            <div
                key={id.get() as u128}
                data-window={kind.key()}
                {class}
                style={style}
                ref={self.window_ref(id)}
                onmousedown={on_focus}
            >
                <div class="window-title" onmousedown={on_drag_start}>
                    <span class={classes!("icon", kind.icon())} aria-hidden="true" />
                    <span class="window-title-text">{self.window_title(kind)}</span>
                    <span
                        class="window-actions"
                        onmousedown={Callback::from(|e: MouseEvent| e.stop_propagation())}
                    >
                        {self.window_tools(ctx, kind)}
                        <span
                            class="window-btn"
                            title={toggle_title}
                            onclick={on_toggle_float}
                        ><span class={toggle_icon} /></span>
                        <span
                            class={classes!("window-btn", ui.maximized.then_some("active"))}
                            title={self.l10n.text(if ui.maximized {
                                "window-restore"
                            } else {
                                "window-maximize"
                            })}
                            onclick={on_maximize}
                        >
                            <span class={classes!("icon", if ui.maximized {
                                "arrows-pointing-in"
                            } else {
                                "arrows-pointing-out"
                            })} />
                        </span>
                        <span class="window-btn" title={self.l10n.text("window-minimize")} onclick={on_minimize}>
                            <span class="icon minus" />
                        </span>
                        {close}
                    </span>
                </div>
                <div class="window-body">{body}</div>
                {resize_handles}
                {dock_height_handle}
            </div>
        }
    }

    /// The buttons a particular window puts in its own titlebar, before the
    /// dock/minimize/close set every window has.
    ///
    /// The mixer's toolbar used to be a row across the top of the surface,
    /// costing it that much height for good. What is left of it is the one
    /// decision made while mixing rather than once — unlocking the surface —
    /// and a cog onto the page holding the rest.
    /// What the edit window is aimed at.
    ///
    /// This field alone, never the press that set it: a press is adopted into it
    /// the moment it arrives (see `SetOpenWindows`), so reading both would mean
    /// a press outliving what it did — a strip deleted from the titlebar would
    /// go on being shown, because the press that aimed at it is still the last
    /// one there was.
    ///
    /// One answer for the titlebar and the body alike; asking differently is how
    /// the buttons came to be missing from a panel plainly showing a strip.
    fn config_aim(&self) -> Option<ConfigTarget> {
        let target = self.aim_of(WindowKind::Config, |ui| ui.config_target)?;
        self.config_exists(target).then_some(target)
    }

    /// Whether what the edit window is aimed at is still in the model.
    ///
    /// A strip can be removed from anywhere: this window's own titlebar, the
    /// strip's danger button, another browser entirely. What is left behind is
    /// an aim at something that is gone — and the panel would draw a form for it
    /// regardless, every field showing the fallback `Config::current` uses
    /// before a target has loaded. Settings invented for a strip that no longer
    /// exists, which is a worse answer than no form at all.
    fn config_exists(&self, target: ConfigTarget) -> bool {
        match target {
            ConfigTarget::Port(id) => self.global.ports().borrow().get(&id).is_some(),
            ConfigTarget::Bus(id) => self.global.buses().borrow().get(&id).is_some(),
            ConfigTarget::Dca(id) => self.global.dcas().borrow().get(&id).is_some(),
            // A route outlives neither end of it.
            ConfigTarget::BusInput(bus, port) => self
                .global
                .buses()
                .borrow()
                .get(&bus)
                .is_some_and(|bus| bus.inputs.contains_key(&port)),
        }
    }

    /// The session the session window is naming, if it is still one there is.
    ///
    /// A session can be removed from this very window, and from any other
    /// browser, so the aim outliving what it named is the ordinary case rather
    /// than an odd one; see [`Self::config_exists`].
    fn session_aim(&self) -> Option<SessionId> {
        let session_id = self.aim_of(WindowKind::Session, |ui| ui.session_target)?;

        self.global
            .sessions()
            .borrow()
            .contains_key(&session_id)
            .then_some(session_id)
    }

    /// What a window is called in its titlebar and on its tab.
    ///
    /// [`WindowKind::title`] for everything whose name is a property of the window
    /// itself. The edit window is the exception: what it is called depends on
    /// what it is *aimed at*, which is not part of its identity the way a
    /// routing window's filter is — so the answer lives here, where the aim is,
    /// rather than being reached for from inside the id.
    fn window_title(&self, id: WindowKind) -> String {
        // A mixer is titled after the view it is showing, which is what tells
        // two of them apart on a row of tabs. The name is the view's rather than
        // the window's: renaming a tab is a change to the arrangement it holds.
        if let WindowKind::Mix(view) = id {
            // Except the one that is not a view of the desk at all: a mixer
            // given over to a bus's sends is named after that bus, since what it
            // is showing is one strip's sources and "Mixer 2" says nothing about
            // which. A target that has gone falls through to the ordinary name —
            // the window is on its way out (`App::close_sends`), and a title
            // naming a bus that is no longer there is worse than a plain one.
            if let Some(feeding) = self.view.feeding(view) {
                let name = match feeding {
                    Feeding::Bus(bus_id) => {
                        let buses = self.global.buses().borrow();
                        buses.get(&bus_id).map(|bus| bus.name.clone())
                    }
                    Feeding::Dca(dca_id) => {
                        let dcas = self.global.dcas().borrow();
                        dcas.get(&dca_id).map(|dca| dca.name.clone())
                    }
                };

                if let Some(name) = name {
                    return self
                        .l10n
                        .msg("window-mix-sends", &args([("name", name.as_str())]));
                }
            }

            return self.view.name_of(view, &self.l10n);
        }

        // Named after the session it is showing, the same way the edit window
        // is named after the strip: one window, so the name is what tells you
        // which of them you are looking at.
        if let WindowKind::Session = id {
            let Some(name) = self.session_aim().and_then(|id| self.session_name(id)) else {
                return self.l10n.text("window-session");
            };

            return self
                .l10n
                .msg("window-session-target", &args([("name", name.as_str())]));
        }

        let WindowKind::Config = id else {
            return id.title(&self.global, &self.l10n);
        };

        let Some(name) = self
            .config_aim()
            .and_then(|target| self.config_name(target))
        else {
            return self.l10n.text("window-config");
        };

        self.l10n
            .msg("window-config-target", &args([("name", name.as_str())]))
    }

    /// What the strip the edit window is aimed at is called.
    fn config_name(&self, target: ConfigTarget) -> Option<String> {
        match target {
            // A route is named after its source, exactly as its strip is: the
            // controls on it are the send's, but the thing you picked is the
            // port feeding the bus.
            ConfigTarget::Port(port_id) | ConfigTarget::BusInput(_, port_id) => {
                Some(self.global.ports().borrow().get(&port_id)?.name.clone())
            }
            ConfigTarget::Bus(bus_id) => {
                Some(self.global.buses().borrow().get(&bus_id)?.name.clone())
            }
            ConfigTarget::Dca(dca_id) => {
                Some(self.global.dcas().borrow().get(&dca_id)?.name.clone())
            }
        }
    }

    /// What a session is called, or the placeholder the picker gives an unnamed
    /// one — a session with no name is the common case right after making one,
    /// and a titlebar reading `Session · ` says less than nothing.
    fn session_name(&self, session_id: SessionId) -> Option<String> {
        let sessions = self.global.sessions().borrow();
        let session = sessions.get(&session_id)?;

        if session.name.is_empty() {
            return Some(self.l10n.text("session-unnamed"));
        }

        Some(session.name.clone())
    }

    /// What the edit window's own buttons act on: the routes of whatever it is
    /// aimed at, and the noun to call it when asking whether to delete it.
    ///
    /// `None` for a route through a bus, which is neither a port nor a bus — it
    /// has no routes of its own to show and nothing to delete, being the pairing
    /// of two things that do.
    fn config_actions(&self, target: ConfigTarget) -> Option<(RoutingFilter, String)> {
        match target {
            ConfigTarget::Port(port_id) => {
                let ports = self.global.ports().borrow();
                let direction = ports.get(&port_id)?.direction;

                Some((
                    RoutingFilter::port(direction, port_id),
                    self.l10n.text("config-noun-port"),
                ))
            }
            ConfigTarget::Bus(bus_id) => Some((
                RoutingFilter::bus(bus_id),
                self.l10n.text("config-noun-bus"),
            )),
            // A DCA is wired to nothing — it carries no signal — so it has no
            // routes for the titlebar's button to show. It is still a thing to
            // delete, which the strip's own danger button does.
            ConfigTarget::BusInput(..) | ConfigTarget::Dca(..) => None,
        }
    }

    /// The button that opens the inspector, offered by both windows that draw
    /// graph objects without being able to say what those objects publish.
    fn inspector_button(&self, ctx: &Context<Self>) -> Html {
        html! {
            <span
                class="window-btn"
                title={self.l10n.text("window-inspector-open")}
                data-test="show-inspector"
                onclick={ctx.link().callback(|_: MouseEvent| {
                    Msg::Press(WindowKind::Inspector, Press::Show)
                })}
            >
                <span class={classes!("icon", WindowKind::Inspector.icon())} />
            </span>
        }
    }

    /// The button that widens a filtered window back to all of what it shows.
    fn clear_filter(&self, ctx: &Context<Self>, id: WindowKind, whole: WindowKind) -> Html {
        html! {
            <span
                class="window-btn"
                title={self.l10n.text("window-clear-filter")}
                data-test="clear-filter"
                onclick={ctx.link().callback(move |_: MouseEvent| Msg::Retarget(id, whole))}
            >
                <span class="icon backspace" />
            </span>
        }
    }

    fn window_tools(&self, ctx: &Context<Self>, id: WindowKind) -> Html {
        let link = ctx.link();

        // A links window says what is connected; the rules window says what asked
        // for it. Reached from here because the matrix is where somebody
        // notices that a cell is held by a rule, and because a matrix has no row
        // of its height to spare for a toolbar of its own.
        if let WindowKind::Graph(graph) = id {
            let rules = WindowKind::Rules(RulesFilter::port(graph.port));
            let clear = id
                .unfiltered()
                .map(|whole| self.clear_filter(ctx, id, whole));

            return html! {
                <>
                    <span
                        class="window-btn"
                        title={self.l10n.text("window-rules-open")}
                        data-test="show-rules"
                        onclick={link.callback(move |_: MouseEvent| Msg::Press(rules, Press::Show))}
                    >
                        <span class={classes!("icon", rules.icon())} />
                    </span>

                    {self.inspector_button(ctx)}
                    {clear}
                </>
            };
        }

        // The rules window is where properties are named, and the inspector is
        // the only place they can be read. Nothing else would tell you that
        // `object.path` exists.
        if let WindowKind::Rules(_) = id {
            let clear = id
                .unfiltered()
                .map(|whole| self.clear_filter(ctx, id, whole));

            return html! {
                <>
                    {self.inspector_button(ctx)}
                    {clear}
                </>
            };
        }

        // A window narrowed to one part of the graph can be widened back to all
        // of it. In the titlebar because what it clears is the window's own
        // identity — the filter is *what this window is*, not a setting inside
        // it — and because a matrix has no row of its height to spare for a
        // toolbar that is empty most of the time.
        if let Some(whole) = id.unfiltered() {
            return self.clear_filter(ctx, id, whole);
        }

        // The edit window's two acts that are not edits: following the strip to
        // its routes, and deleting it. Neither changes a field, and both end
        // what the window is doing, so they belong with the window's own buttons
        // rather than in the form among the settings they are not.
        if id == WindowKind::Config
            && let Some(target) = self.config_aim()
            && let Some((routes, noun)) = self.config_actions(target)
        {
            let confirm = self.confirm_remove.then(|| {
                html! {
                    <ContextMenu
                        icon="trash"
                        prompt={self.l10n.text("config-remove-prompt")}
                        anchor={self.remove_anchor.clone()}
                        on_close={link.callback(|()| Msg::ArmRemove(false))}
                    >
                        <p class="form-hint">
                            {self.l10n.msg(
                                "config-remove-cascade",
                                &args([("noun", noun.as_str())]),
                            )}
                        </p>
                        <button
                            class="btn btn-danger"
                            data-test="config-remove-confirm"
                            onclick={link.callback(|_: MouseEvent| Msg::RemoveTarget)}
                        >
                            <span class="icon trash" />
                            <span>{self.l10n.text("config-remove")}</span>
                        </button>
                    </ContextMenu>
                }
            });

            return html! {
                <>
                    <span
                        class="window-btn"
                        title={self.l10n.msg(
                            "config-routes-hint",
                            &args([("noun", noun.as_str())]),
                        )}
                        data-test="config-routes"
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::Press(WindowKind::Routing(routes), Press::Show)
                        })}
                    >
                        <span class={classes!("icon", WindowKind::Routing(routes).icon())} />
                    </span>
                    <span
                        ref={self.remove_anchor.clone()}
                        class={classes!("window-btn", self.confirm_remove.then_some("active"))}
                        title={self.l10n.msg(
                            "config-remove-hint",
                            &args([("noun", noun.as_str())]),
                        )}
                        data-test="config-remove"
                        onclick={link.callback(|_: MouseEvent| Msg::ArmRemove(true))}
                    >
                        <span class="icon trash" />
                    </span>
                    {confirm}
                </>
            };
        }

        // The lock is this mixer's, not the mixers': the pencil is in one
        // titlebar and what it unlocks is the arrangement under it.
        let WindowKind::Mix(view) = id else {
            return html!();
        };

        let editing = self.view.editing(view);

        html! {
            <>
                <span
                    class={classes!("window-btn", editing.then_some("active"))}
                    title={self.l10n.text(if editing { "mix-editing-hint" } else { "mix-edit-hint" })}
                    aria-pressed={editing.to_string()}
                    data-test="mix-edit"
                    onclick={link.callback(move |_: MouseEvent| Msg::SetEditing(view, !editing))}
                >
                    <span class="icon pencil-square" />
                </span>

            </>
        }
    }

    /// Render a minimized window as one title in the dock.
    ///
    /// The title is dragged exactly as a window's own titlebar is, and lands in
    /// a dock the same way — a minimized window was the one thing in the
    /// workspace that could not be moved without first being brought back, put
    /// somewhere, and minimized again. What it cannot do is follow the pointer:
    /// there is no window to pop out, only a title standing in a dock, so it
    /// stays where it is and dims while the dock it would land in lights up.
    fn render_minimized(&self, ctx: &Context<Self>, id: api::WindowId, kind: WindowKind) -> Html {
        let on_close = ctx.link().callback(move |_| Msg::Close(kind));
        let on_drag_start = ctx
            .link()
            .callback(move |e: MouseEvent| Msg::DragStart(id, DragFrom::Titlebar, e));

        let close = kind.closable().then(|| {
            html! {
                <span class="window-btn" title={self.l10n.text("window-close")} onclick={on_close}>
                    <span class="icon x-mark" />
                </span>
            }
        });

        let carried = self.drag.is_some_and(|drag| drag.id == id && drag.moved);

        html! {
            <div
                key={id.get() as u128}
                data-window={kind.key()}
                class={classes!("window", "window-minimized", carried.then_some("window-carried"))}
                ref={self.window_ref(id)}
            >
                // No `onclick`: the press that expands one of these is answered
                // in `Msg::DragEnd`, because a drag has a full-viewport catcher
                // under the pointer by the time the button comes back up and
                // there is no click left for the title to hear.
                <div
                    class="window-title"
                    onmousedown={on_drag_start}
                    title={self.l10n.text("window-expand")}
                >
                    <span class={classes!("icon", kind.icon())} aria-hidden="true" />
                    <span class="window-title-text">{self.window_title(kind)}</span>
                    <span
                        class="window-actions"
                        onmousedown={Callback::from(|e: MouseEvent| e.stop_propagation())}
                    >
                        <span class="window-btn" title={self.l10n.text("window-expand")} onclick={
                            ctx.link().callback(move |_| Msg::Restore(id))
                        }>
                            <span class="icon plus" />
                        </span>
                        {close}
                    </span>
                </div>
            </div>
        }
    }

    /// Disable analysis on every currently-analyzed target.
    fn close_rta(&mut self) {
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
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect("missing global");

        let link = ctx.link();
        let _ports = global.on_ports(link.callback(|_| Msg::Changed));
        let _buses = global.on_buses(link.callback(|_| Msg::Changed));
        let _dcas = global.on_dcas(link.callback(|_| Msg::Changed));
        let _sessions = global.on_sessions(link.callback(|()| Msg::Changed));
        let _config = global.on_config(link.callback(|_| Msg::Changed));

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

        let (view, _view_handle) = ctx
            .link()
            .context::<MixView>(ctx.link().callback(Msg::SetMixView))
            .expect("missing mix view");

        // The surface as it ships, before anything stored is read over it. A
        // session that has never been arranged announces no layout at all, so
        // there is nothing arriving to put a mixer up — and a workspace that
        // came up empty would have no way back, since what opens the windows is
        // in the windows. This used to be installed by `changed` on the way to
        // being ready; the app now draws this component only once it is, so it
        // is what the component starts life holding.
        let default = DecodedLayout::default();

        let mut manager = Self {
            global,
            _global_handle,
            _ports,
            _buses,
            _dcas,
            _sessions,
            _config,
            l10n,
            _l10n_handle,
            errors,
            _errors_handle,
            open_windows,
            _open_windows_handle,
            view,
            _view_handle,
            confirm_remove: false,
            remove_anchor: NodeRef::default(),
            viewport_listener: None,
            windows: default.windows,
            window_refs: RefCell::new(HashMap::new()),
            tab_refs: RefCell::new(HashMap::new()),
            plugin_selects: RefCell::new(HashMap::new()),
            plugin_sections: RefCell::new(HashMap::new()),
            window_toggled: RefCell::new(HashMap::new()),
            window_expanded: RefCell::new(HashMap::new()),
            on_rta_attack: link.callback(Msg::SetRtaAttack),
            on_rta_release: link.callback(Msg::SetRtaRelease),
            on_dsp_view: link.callback(Msg::SetDspView),
            on_settings_tab: link.callback(Msg::SetSettingsTab),
            on_reset_layout: link.callback(|()| Msg::ResetLayout),
            tabs_ref: NodeRef::default(),
            row_ref: NodeRef::default(),
            dock_widths: default.dock_widths,
            layout_payload: None,
            stored: RefCell::new(HashMap::new()),
            dirty: RefCell::new(BTreeSet::new()),
            drag: None,
            dock_target: None,
            rta_open: false,
            rta_was_active: false,
            resize: None,
            dock_resize: None,
            dock_height_resize: None,
        };
        manager.load_layout();

        // What is open is derived from the windows, and everything outside this
        // manager reads it from the app. Said here as well as in `load_layout`,
        // because a session with nothing stored takes the early way out of that
        // and the shipped mixer above would then be open without anything else
        // having been told.
        manager.publish_open();
        manager
    }

    fn rendered(&mut self, ctx: &Context<Self>, first_render: bool) {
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
    /// date. Both are told to this component rather than worked out from the
    /// layout going missing, because a layout is missing for a third reason as
    /// well: it has been written and its update has not come back yet.
    ///
    /// The *first* sync is not one of them: the app draws nothing until it is
    /// ready, so this component is created against a model that is already
    /// whole and starts life holding the surface as it ships (see `create`).
    /// What is left here is every time after that, when the surface stays up
    /// through the restating rather than being taken away and put back.
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        // A dropped connection puts the windows away, since the graph they point
        // at is restated from scratch, and the layout announced on the way back
        // is what puts them up again. That layout is usually the one already
        // applied, so the payload remembered to keep this from replaying its own
        // writes has to go with the connection: held onto, it reads the
        // re-announcement as an echo and leaves the surface empty.
        if !ctx.props().ready {
            self.layout_payload = None;
            return true;
        }

        // A session that has never been arranged announces no layout at all, so
        // nothing would arrive to replace what the last one was showing. Joining
        // is therefore what puts the surface back to what it ships as, and
        // whatever layout that session does have lands on top of it a moment
        // later.
        // Becoming ready counts as well as changing session. A first connect
        // joins the session it already thought it was in, so nothing *changes*
        // and this would never run — which was invisible only for as long as the
        // mixer was on screen unconditionally. Now that it is an ordinary
        // window, a surface nobody has arranged has to be given the one it ships
        // with, or it comes up empty.
        if ctx.props().session != old.session || !old.ready {
            self.apply_layout(DecodedLayout::default());
            self.layout_payload = None;
        }

        self.load_layout();
        true
    }

    fn update(&mut self, _ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            // Not persisted, deliberately. A drag of the browser's own edge is a
            // continuous stream of these, and one database write per frame of it
            // would be the cost of a correction that is free anyway: the moved
            // geometry is in `windows`, so the next thing that does persist
            // carries it, and a layout is re-contained on load regardless.
            Msg::ViewportResized => {
                let mut changed = self.contain_floating();

                // Each stored share still holds, but what it comes out as in
                // pixels may no longer be a dock that can be used.
                let viewport_width = viewport_size().0;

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
            Msg::Changed => {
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

                // A closed window whose subject has been removed is one nothing
                // can ever open again, so its row goes. Here because this is
                // where the model having moved is noticed at all.
                self.prune();
                true
            }
            Msg::SetOpenWindows(open_windows) => {
                let should_persist =
                    self.open_windows.persistence_revision() != open_windows.persistence_revision();
                // Everything that has just been opened, whether or not it has
                // ever been placed. The two are not the same question, and
                // answering only the first is what made a window that had been
                // opened once before open behind whatever was in front of it.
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

                // A window replaced in place *is* the same window now, showing
                // something else — which is what "in place" always meant and
                // what identity keyed on content could not say. Same window,
                // same box, same position in its dock, and the one row it is
                // stored in changes what it says the window shows.
                if let Some((from, to)) = self.open_windows.retargeted()
                    && let Some(id) = self.find(from)
                    && let Some(window) = self.windows.get_mut(&id)
                {
                    window.kind = to;
                    self.dirty.borrow_mut().insert(id);
                }

                // Closed windows keep their record, so reopening one puts it
                // back where it was left rather than positioning it afresh.
                for kind in closed {
                    if let Some(id) = self.find(kind)
                        && let Some(window) = self.windows.get_mut(&id)
                        && window.open
                    {
                        window.open = false;
                        self.dirty.borrow_mut().insert(id);
                    }
                }

                // A press that named a strip to edit is adopted onto the window
                // that will show it, so it is what that window's row stores and
                // what the panel still shows once the press itself has been
                // superseded. Before the persist below, or the write would carry
                // the previous aim.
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

                if should_persist {
                    for kind in opened {
                        // The query that keeps every "there is one of that
                        // window" rule: a press asks to see something, and this
                        // takes over the window already showing it rather than
                        // making a second one. Only when there is none is a
                        // window made, and only then is it placed — one that has
                        // been moved since keeps where it was left, and one that
                        // was merely closed keeps its box.
                        let fresh = self.find(kind).is_none();
                        let id = self.find_or_create(kind);

                        if let Some(window) = self.windows.get_mut(&id) {
                            window.open = true;
                        }

                        self.dirty.borrow_mut().insert(id);

                        // First in its dock rather than last: a window is placed
                        // at the moment it is asked for, and the dock it lands
                        // in already holds whatever was asked for before it, so
                        // appending puts the one thing the hand is reaching for
                        // furthest from the top and, in a dock that is already
                        // full, off the bottom of it.
                        if fresh {
                            let side = self.dock_for(kind);
                            let docked = self.docked_window_ids(side, Some(id));
                            dock_window_at(&mut self.windows, side, docked, id, 0);
                            self.dirty
                                .borrow_mut()
                                .extend(docked_ids(&self.windows, side));
                        }

                        // And it is given the dock to itself. A side dock is one
                        // column, so a third window opened onto two already
                        // there is three panels sharing the height and none of
                        // them tall enough to read; the others stay as titles,
                        // one press from being back.
                        //
                        // The centre is left alone, because it already answers
                        // this: what is in it takes the whole of the room and
                        // the windows take turns as tabs, so there is nothing
                        // for a minimize to win back there.
                        let Some(window) = self.windows.get(&id) else {
                            continue;
                        };

                        let (floating, dock) = (window.ui.floating, window.ui.dock);

                        if floating || dock == DockSide::Center {
                            continue;
                        }

                        for other in self.docked_window_ids(dock, Some(id)) {
                            if let Some(window) = self.windows.get_mut(&other) {
                                window.ui.minimized = true;
                                self.dirty.borrow_mut().insert(other);
                            }
                        }
                    }

                    // Whatever the press asked to see is brought forward, opened
                    // by it or not. Being open is not being looked at: in the
                    // centre the windows take turns, so a press naming one
                    // already sitting behind another was a press that did
                    // nothing. A minimized one is restored for the same reason —
                    // there is no focusing something collapsed to its title.
                    //
                    // Right everywhere else too, and cheap: docked panels do not
                    // overlap, so all this decides is which tab is up and which
                    // floating window is on top.
                    if let Some(kind) = self.open_windows.asked_for()
                        && let Some(id) = self.find(kind)
                    {
                        if let Some(window) = self.windows.get_mut(&id) {
                            window.ui.minimized = false;
                        }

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
            Msg::SetEditing(view, editing) => {
                self.view.set_editing(view, editing);
                false
            }
            // Opens rather than toggles: a press that names the page to show
            // has asked to see it, and a settings window already up on another
            // page is not an answer to that.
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
            // An effect used to be named by a press against the chain window,
            // which then had to be written into that window's row so the panel
            // could be rebuilt from it. An effect is a window of its own now, so
            // the press names it directly and there is nothing to remember.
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

                // Gone, so the window stops being aimed at it — and says so, as
                // it does whenever it is aimed at nothing.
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
                        ConfigTarget::BusInput(..) => {}
                    }

                    // Deleting from here is done with the window: it was open on
                    // that strip, and what it would have left behind is an empty
                    // panel saying to press a cog. Removing the *strip* from its
                    // own danger button leaves the window up, because there the
                    // window is not what the press was about.
                    self.open_windows.close(WindowKind::Config);
                }

                self.persist_dirty();
                true
            }
            Msg::Retarget(from, to) => {
                // Through the same press everything else goes through, so the
                // open set and the box move together; see `Press::Retarget`.
                self.open_windows.retarget(from, to);
                false
            }
            Msg::SelectPlugin(host, plugin) => {
                // `entry` conjures the window's own defaults if it has never
                // been placed, which is exactly the case this has to survive:
                // choosing an effect is often the first thing done to a panel
                // that was only just opened.
                let window = self.find_or_create(WindowKind::Plugins(host));
                let Some(ui) = self.ui_mut(window) else {
                    return false;
                };

                if ui.selected == plugin {
                    return false;
                }

                ui.selected = plugin;
                self.persist_dirty();
                true
            }
            // The section beside the slot, written the same way and for the same
            // reason: both say what one plugin window is showing, and a window
            // that came back on a different band of the same equalizer has
            // forgotten as much as one that came back on a different effect.
            // Written on the row of the window that reported it, which is the
            // effect's own window and not the rail's: the section is part of
            // what *that* window is showing, and the two now read their own
            // rows back.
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
            // What an inspecting window has open, written where every other
            // thing a window shows is: on that window's own row.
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
            Msg::SetExpanded(id, expanded) => {
                let Some(ui) = self.ui_mut(id) else {
                    return false;
                };

                if ui.expanded == expanded {
                    return false;
                }

                ui.expanded = expanded;
                self.persist_dirty();
                true
            }
            // On the keying window's own row, like every other aim. It was a
            // field of the layout while "there is one of that window" was a fact
            // about identity; it is a rule the manager keeps now, so the answer
            // lives where the window does.
            Msg::SelectSidechain(target) => {
                let id = self.find_or_create(WindowKind::Sidechains);
                let Some(ui) = self.ui_mut(id) else {
                    return false;
                };

                if ui.sidechain_target == target {
                    return false;
                }

                ui.sidechain_target = target;
                self.persist_dirty();
                true
            }
            Msg::ToggleFloat(id) => {
                let ui = self.ui(id);

                if !ui.floating {
                    let ui = self.float_geometry(id, ui);
                    self.set_ui(id, ui);
                } else {
                    // The dock button has no pointer position to target, so put
                    // the window after the existing expanded windows of the dock
                    // it came out of.
                    let docked = self.docked_window_ids(ui.dock, Some(id));
                    let index = docked.len();
                    dock_window_at(&mut self.windows, ui.dock, docked, id, index);
                    self.dirty
                        .borrow_mut()
                        .extend(docked_ids(&self.windows, ui.dock));
                }

                self.raise(id);
                self.persist_dirty();
                true
            }
            // Focusing renumbers every window's `z`, so every row moved.
            //
            // A tab and a titlebar have both already answered the press by the
            // time this arrives — see `Msg::DragStart`, which is where a press
            // takes effect — so this is usually a raise that changes nothing.
            // It is kept for the presses that do not begin there.
            Msg::Focus(id) => {
                let changed = self.raise(id);

                if changed {
                    self.persist_dirty();
                }

                changed
            }
            // Maximizing does not move the window: it is still docked or
            // floating exactly where it was, and is simply being drawn over
            // everything until it is put back.
            Msg::ToggleMaximize(id) => {
                let mut ui = self.ui(id);
                ui.maximized = !ui.maximized;
                ui.minimized = false;
                self.set_ui(id, ui);
                self.raise(id);
                self.persist_dirty();
                true
            }
            Msg::Minimize(id) => {
                let mut ui = self.ui(id);

                // A floating window has no current dock position. Put its
                // minimized title after the existing residents of the dock it
                // belongs to, while retaining its floating geometry for
                // restoration.
                if ui.floating {
                    let docked = self.docked_window_ids(ui.dock, Some(id));
                    let index = docked.len();
                    order_in_dock(&mut self.windows, ui.dock, docked, id, index);
                    self.dirty
                        .borrow_mut()
                        .extend(docked_ids(&self.windows, ui.dock));
                    ui = self.ui(id);
                }

                ui.minimized = true;
                self.set_ui(id, ui);
                self.raise(id);
                self.persist_dirty();
                true
            }
            Msg::Restore(id) => {
                let mut ui = self.ui(id);
                ui.minimized = false;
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
            // **A press on a tab or a titlebar takes effect here**, on the way
            // down, and is written here — not on the click that follows it.
            //
            // There may not be one. A drag is caught by a `.window-drag-catcher`
            // over the whole viewport, and this is what puts it there, so the
            // `mouseup` after a plain press lands on the catcher rather than on
            // the tab. The browser then delivers the `click` to whatever the two
            // have in common, which is neither of them, and `Msg::Focus` never
            // arrives. That it *sometimes* did — when the release beat the
            // render that adds the catcher — is what made pressing a tab in the
            // centre look unreliable rather than broken.
            //
            // Raising it here was never the missing half: `bring_to_front`
            // renumbers every `z` and this path marked none of them, so the
            // press moved the live arrangement and nothing else, and the next
            // `load_layout` put the stored one back over it. See `raise`.
            Msg::DragStart(id, from, e) => {
                self.remember_docked_geometry(id);
                let ui = self.ui(id);

                e.prevent_default();
                self.resize = None;
                self.dock_resize = None;
                self.dock_height_resize = None;
                self.dock_target = None;

                if self.raise(id) {
                    self.persist_dirty();
                }

                let (origin_x, origin_y) = if ui.floating {
                    (ui.x, ui.y)
                } else {
                    // What was taken hold of, not what it names: a background
                    // tab's window is not on screen at all, so measuring its
                    // panel would be measuring a node that has been taken out of
                    // the document and pinning the window to the corner.
                    let held = match from {
                        DragFrom::Titlebar => self.window_ref(id),
                        DragFrom::Tab => self.tab_ref(id),
                    };

                    held.cast::<HtmlElement>()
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
                    moved: false,
                });

                true
            }
            Msg::DragMove(e) => {
                let Some(mut drag) = self.drag else {
                    return false;
                };

                let mut ui = self.ui(drag.id);

                // A minimized window is a title in a dock and nothing else, so
                // dragging one moves it *between* docks rather than out of one:
                // there is nothing to pop out, and floating it would only make
                // it a title drawn in a dock that no longer says it is in one.
                // The dock under the pointer is still the answer, so it is asked
                // for whether the window is floating or not.
                if ui.minimized {
                    if !drag.moved {
                        let moved_x = (e.client_x() as f64 - drag.start_x).abs();
                        let moved_y = (e.client_y() as f64 - drag.start_y).abs();

                        if moved_x < DRAG_THRESHOLD && moved_y < DRAG_THRESHOLD {
                            return false;
                        }

                        drag.moved = true;
                        self.drag = Some(drag);
                    }

                    self.dock_target =
                        self.dock_target_at(drag.id, e.client_x() as f64, e.client_y() as f64);

                    return true;
                }

                if drag.undock && !ui.floating {
                    let moved_x = (e.client_x() as f64 - drag.start_x).abs();
                    let moved_y = (e.client_y() as f64 - drag.start_y).abs();

                    if moved_x < DRAG_THRESHOLD && moved_y < DRAG_THRESHOLD {
                        return false;
                    }

                    // Dragged out rather than pressed out, so the pointer says
                    // where it goes and only the size comes from the window.
                    ui = self.float_geometry(drag.id, ui);
                }

                // Past here it is a drag: either the pointer cleared the
                // threshold, or the window was already floating and has just
                // been moved.
                if !drag.moved {
                    drag.moved = true;
                    self.drag = Some(drag);
                }

                let (viewport_width, viewport_height) = viewport_size();
                ui.x = (e.client_x() as f64 - drag.dx)
                    .clamp(0.0, (viewport_width - ui.width).max(0.0));
                ui.y = (e.client_y() as f64 - drag.dy)
                    .clamp(0.0, (viewport_height - ui.height).max(0.0));
                let floating = ui.floating;
                self.set_ui(drag.id, ui);

                self.dock_target = if floating {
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
                    let minimized = self.ui(drag.id).minimized;

                    // A press that never moved is a click, and the only thing a
                    // minimized title is clicked for is to come back. It cannot
                    // be an `onclick` on the title: pressing one starts a drag,
                    // and a drag lays a catcher over the whole viewport before
                    // the button is released.
                    if minimized && !drag.moved {
                        let mut ui = self.ui(drag.id);
                        ui.minimized = false;
                        self.set_ui(drag.id, ui);
                        self.raise(drag.id);
                        self.persist_dirty();
                        return true;
                    }

                    if allow_dock && let Some((side, index)) = dock_target {
                        let docked = self.docked_window_ids(side, Some(drag.id));
                        dock_window_at(&mut self.windows, side, docked, drag.id, index);

                        // Docking is what *restores* a window, and this one was
                        // not asked to come back — it was asked to stand
                        // somewhere else. Put back what the drop cleared.
                        if minimized && let Some(ui) = self.ui_mut(drag.id) {
                            ui.minimized = true;
                        }

                        self.dirty
                            .borrow_mut()
                            .extend(docked_ids(&self.windows, side));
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
                self.dock_resize = None;
                self.dock_height_resize = None;
                self.dock_target = None;

                // Marked but not written: the resize itself writes when the
                // pointer is let go, and every row this moved goes with it.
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

                let ui = resized(
                    resize.start_ui,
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
                self.resize = None;
                self.dock_height_resize = None;
                self.dock_target = None;

                self.dock_resize = Some(DockResize {
                    side,
                    start_x: e.client_x() as f64,
                    start_percent,
                });
                true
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
            // Every window closed, every dock back to its share, every panel
            // back to its own height. The analyzer and the mixer survive it,
            // because neither is open by anybody's choice.
            Msg::ResetLayout => {
                // Every window this session had is closed rather than deleted:
                // the rows are the session's and a reset is an arrangement, not
                // an erasure. What was there keeps its box, so a window reopened
                // afterwards is where it was left.
                for window in self.windows.values_mut() {
                    window.open = false;
                }

                let layout = DecodedLayout::default();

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

                // The side that was dragged, and nothing else. The other side is
                // not defined in terms of it — the centre is what the two leave
                // over — so there is nothing about it to write.
                self.persist_dock(resize.side);
                true
            }
            Msg::DockHeightStart(id, e) => {
                let ui = self.ui(id);

                // Nothing in the centre offers this edge, and nothing else may
                // set one behind its back.
                if ui.floating || ui.dock == DockSide::Center {
                    return false;
                }

                e.prevent_default();
                e.stop_propagation();
                self.drag = None;
                self.resize = None;
                self.dock_resize = None;
                self.dock_target = None;
                self.remember_docked_geometry(id);

                // Measured rather than read back, so the first drag of a window
                // that has been sharing the dock starts from the height it is
                // actually showing.
                let start_height = self
                    .window_ref(id)
                    .cast::<HtmlElement>()
                    .map(|el| el.get_bounding_client_rect().height())
                    .or(self.ui(id).dock_height)
                    .unwrap_or(MIN_DOCK_HEIGHT);

                self.dock_height_resize = Some(DockHeightResize {
                    id,
                    start_y: e.client_y() as f64,
                    start_height,
                });
                true
            }
            Msg::DockHeightMove(e) => {
                let Some(resize) = self.dock_height_resize else {
                    return false;
                };

                let mut ui = self.ui(resize.id);
                ui.dock_height = Some(resized_dock_height(
                    resize.start_height,
                    e.client_y() as f64 - resize.start_y,
                    viewport_size().1,
                ));
                self.set_ui(resize.id, ui);
                true
            }
            Msg::DockHeightEnd => {
                let was = self.dock_height_resize.take();
                if was.is_some() {
                    self.persist_dirty();
                }
                was.is_some()
            }
            Msg::Close(id) => {
                match id {
                    // Closing the analyzer also stops the analysis: leaving the
                    // sources on would have the backend computing spectra that
                    // nothing is drawing. The panel itself goes now rather than
                    // when the last of those requests comes back.
                    WindowKind::Rta => {
                        self.rta_open = false;
                        self.close_rta();
                    }
                    // A mixer's arrangement goes with it. It is the window's
                    // own: leaving it behind would mean the next mixer opened
                    // inherited a set of hidden strips nobody chose, and there
                    // would be no way to reach it to clear them.
                    WindowKind::Mix(view) => {
                        self.open_windows.close(id);
                        self.view.remove_view(view);
                    }
                    // Closed, not toggled: a close button is only ever reachable
                    // on a window that is up, and asking to toggle it is asking
                    // for it back if that ever stops being true.
                    id => self.open_windows.close(id),
                }

                true
            }
            Msg::WebSocketError(error) => {
                self.errors.emit(Error::from(error));
                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        // Determine which windows are present, then split by placement. A
        // minimized title stays in the sequence of the dock it belongs to, at
        // its saved order. One bucket per dock, in the order `DockSide::ALL` is
        // written.
        let mut docked: [Vec<(api::WindowId, Window)>; 3] = [Vec::new(), Vec::new(), Vec::new()];
        let mut floating = Vec::new();
        let mut maximized = Vec::new();

        for (id, window) in self.present_windows() {
            // A maximized window is drawn over the whole workspace, so it leaves
            // the dock it is in rather than stretching it. Where it belongs is
            // untouched, which is what putting it back means.
            if window.ui.maximized && !window.ui.minimized {
                maximized.push(self.render_window(ctx, id, &window));
                continue;
            }

            if window.ui.floating && !window.ui.minimized {
                floating.push(self.render_window(ctx, id, &window));
                continue;
            }

            match window.ui.dock {
                DockSide::Left => docked[0].push((id, window)),
                DockSide::Center => docked[1].push((id, window)),
                DockSide::Right => docked[2].push((id, window)),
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
        } else if let Some(resize) = &self.resize {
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
        } else if self.dock_resize.is_some() {
            Some(html! {
                <div
                    class="window-drag-catcher window-resizing-west"
                    onmousemove={ctx.link().callback(Msg::DockResizeMove)}
                    onmouseup={ctx.link().callback(|_| Msg::DockResizeEnd)}
                    onmouseleave={ctx.link().callback(|_| Msg::DockResizeEnd)}
                />
            })
        } else {
            self.dock_height_resize.map(|_| {
                html! {
                    <div
                        class="window-drag-catcher window-resizing-south"
                        onmousemove={ctx.link().callback(Msg::DockHeightMove)}
                        onmouseup={ctx.link().callback(|_| Msg::DockHeightEnd)}
                        onmouseleave={ctx.link().callback(|_| Msg::DockHeightEnd)}
                    />
                }
            })
        };

        let mut docks = docked
            .into_iter()
            .zip(DockSide::ALL)
            .map(|(present, side)| {
                let dropping = self
                    .dock_target
                    .filter(|(target, _)| *target == side)
                    .map(|(_, index)| index);

                // The centre is where whatever needs the room goes, so two things
                // in it do not share the room — they take turns. The one in front
                // is the one showing, which means a tab is pressed by focusing it
                // and nothing new has to be remembered to know which is up.
                //
                // A drag over an occupied centre is offering to add a turn, so the
                // tabs come out for it even when there is only one so far: what a
                // drop there does is add a tab, and that is where it should be seen
                // about to happen.
                //
                // They stay out for the whole of a drag rather than only while it
                // is over them, because the strip is the target: one that appears
                // when aimed at and vanishes when missed is one whose region moves
                // while it is being aimed for. The drag that shows it is often the
                // strip's own tab being pulled out of it, which is what leaves a
                // single window here.
                let tabbed = side == DockSide::Center
                    && !present.is_empty()
                    && (present.len() > 1
                        || dropping.is_some()
                        || self.drag.is_some_and(|drag| drag.moved));

                let front = tabbed
                    .then(|| present.iter().max_by_key(|(id, window)| (window.ui.z, *id)))
                    .flatten()
                    .map(|(id, _)| *id);

                let tabs = tabbed.then(|| {
                    let mut tabs = Vec::with_capacity(present.len() + 1);

                    for (index, (id, window)) in present.iter().enumerate() {
                        let (id, kind) = (*id, window.kind);
                        if dropping == Some(index) {
                            tabs.push(html! { <span class="tab tab-drop" /> });
                        }

                        let onclick = ctx.link().callback(move |_: MouseEvent| Msg::Focus(id));

                        // A tab is the window, so it is dragged like its
                        // titlebar: the same drag, the same ghost tab saying
                        // where it lands, and the same drop that would have
                        // moved it to another dock moves it along this row
                        // instead. Below the drag threshold nothing is pulled
                        // out and the press is still just a press, which is what
                        // leaves `onclick` doing what it did.
                        // The middle button closes the tab, as it does everywhere
                        // else tabs are. Taken on mousedown as well as on the
                        // click, because the browser's own middle-click gesture
                        // (autoscroll) starts there and would otherwise be armed
                        // over the surface — and a middle press is never a drag,
                        // so this is also what keeps it from starting one.
                        let ondrag = ctx.link().callback(move |e: MouseEvent| {
                            if e.button() == MIDDLE_BUTTON {
                                e.prevent_default();
                                return Msg::Nothing;
                            }

                            Msg::DragStart(id, DragFrom::Tab, e)
                        });

                        let onauxclick = ctx.link().batch_callback(move |e: MouseEvent| {
                            (e.button() == MIDDLE_BUTTON && kind.closable()).then(|| {
                                e.prevent_default();
                                Msg::Close(kind)
                            })
                        });

                        tabs.push(html! {
                            <button
                                type="button"
                                ref={self.tab_ref(id)}
                                class={classes!("tab", (front == Some(id)).then_some("active"))}
                                aria-pressed={(front == Some(id)).to_string()}
                                onmousedown={ondrag}
                                {onauxclick}
                                {onclick}
                            >
                                <span class={classes!("icon", kind.icon())} aria-hidden="true" />
                                <span class="tab-text">{self.window_title(kind)}</span>
                            </button>
                        });
                    }

                    if dropping.is_some_and(|index| index >= present.len()) {
                        tabs.push(html! { <span class="tab tab-drop" /> });
                    }

                    html! { <div class="window-tabs" ref={self.tabs_ref.clone()}>{ for tabs }</div> }
                });

                let nodes = present
                    .into_iter()
                    .filter(|(id, _)| front.is_none_or(|front| front == *id))
                    .map(|(id, window)| {
                        if window.ui.minimized {
                            self.render_minimized(ctx, id, window.kind)
                        } else {
                            self.render_window(ctx, id, &window)
                        }
                    })
                    .collect::<Vec<_>>();

                let occupied = !nodes.is_empty();
                let targeted = dropping.is_some();
                let count = nodes.len();
                let mut with_slots = Vec::with_capacity(count + 1);

                // Where the drop is being offered is said once. In a tabbed
                // centre the tabs say it, and a slot wedged between the panels
                // as well would be pointing at a place a window cannot go: there
                // is only ever one of them on show.
                let slots = dropping.filter(|_| !tabbed);

                for (index, node) in nodes.into_iter().enumerate() {
                    if slots == Some(index) {
                        with_slots.push(html! {
                            <div key="drop-slot" class="window-dock-drop-slot" />
                        });
                    }

                    with_slots.push(node);
                }

                if slots.is_some_and(|index| index >= count) {
                    with_slots.push(html! {
                            <div key="drop-slot" class="window-dock-drop-slot" />
                        });
                }

                // The dock the window was lifted out of keeps its room for the
                // length of the drag. Collapsing it the moment the window leaves
                // is the surface jumping sideways under a gesture that has not
                // finished — and the room is only given back at all if the drop
                // lands somewhere else, which is not known until it lands. So it
                // is given back once, on the drop, rather than at the start and
                // then taken again on every drag back over it.
                //
                // `dock_target_at` asks the same question of the same method, so
                // a dock standing here is a dock that can be aimed at over the
                // whole of what is standing.
                let reserved = !occupied && self.dock_reserved(side);

                // A drop offered into a side dock holding nothing is a preview of
                // where the window would land, and a preview that takes up room
                // moves the very thing it is being previewed against: the whole
                // surface slides sideways each time a drag crosses the edge, and
                // back again when it leaves. There is nothing in an empty dock to
                // be displaced by, so it is laid over the row instead of into it.
                //
                // Not when the room is already reserved above — there the preview
                // has somewhere of its own to be drawn, and drawing it over the
                // top would be covering the gap it is being previewed into.
                //
                // Only the sides. The centre has no edge of its own to be pinned
                // to, being what the sides leave over, and it holds the row open
                // whether or not anything is in it.
                let overlay =
                    targeted && !occupied && !reserved && side.width_index().is_some();

                // A share of the viewport rather than a pixel width, so the browser
                // holds the proportion through a window resize on its own. The
                // centre is given none and takes what is left.
                let style = self
                    .dock_width(side)
                    .map(|percent| format!("flex: 0 0 {percent}%; width: {percent}%;"));

                // Render a dock when it holds any windows, when a drag is asking to
                // put one there, or when it is holding the room a drag took out of
                // it; otherwise it collapses and what is beside it reclaims the
                // width. Which dock a drag is offering is worked out from the
                // workspace, not from the docks, so an absent one does not have to
                // be standing there to be aimed at.
                (occupied || targeted || reserved).then(|| {
                    html! {
                        <div
                            class={classes!(
                                "window-dock",
                                side.class(),
                                targeted.then_some("window-dock-targeted"),
                                overlay.then_some("window-dock-empty"),
                            )}
                            style={style}
                        >
                            {tabs}
                            { for with_slots }
                        </div>
                    }
                })
            });

        let left = docks.next().flatten();
        let center = docks.next().flatten();
        let right = docks.next().flatten();

        // The handle that moves a side dock's share, one per side that is on
        // screen. The centre has none of its own: it is what the sides leave
        // over, so its edges are already being dragged whenever theirs are.
        //
        // Drawn from the centre rather than from the dock it moves, because what
        // it drags is the *seam*, and a seam is the workspace's — the same
        // reason the gap between two docks is set here and not padded on by
        // either of them. A handle inside the dock could only ever be a few
        // pixels inside its own edge: the dock scrolls what it holds, so
        // anything of its own reaching out into the gap is clipped away at
        // exactly the edge it was reaching past.
        let seam = |side: DockSide, present: bool| {
            present.then(|| {
                html! {
                    <div
                        class={classes!(
                            "window-dock-seam",
                            side.seam_class(),
                            self.dock_resize
                                .is_some_and(|resize| resize.side == side)
                                .then_some("window-dock-seam-active"),
                        )}
                        title={self.l10n.text("window-resize-dock")}
                        onmousedown={ctx.link().callback(move |e: MouseEvent| {
                            Msg::DockResizeStart(side, e)
                        })}
                    />
                }
            })
        };

        let left_seam = seam(DockSide::Left, left.is_some());
        let right_seam = seam(DockSide::Right, right.is_some());

        html! {
            <div class="workspace-row" ref={self.row_ref.clone()}>
                { left }
                // The centre is a region rather than a dock that comes and goes.
                // Both sides are a fixed share of the row, so with nothing
                // holding the middle open the right dock has nothing pushing it
                // right and slides across the screen — which happens exactly
                // when the last window is dragged out of the centre, moving the
                // drop target out from under a drag already in progress. The
                // wrapper is always here, so what the sides leave over is always
                // where it was, occupied or not.
                <div class="workspace-center">
                    { left_seam }
                    { center }
                    { right_seam }
                </div>
                { right }
                { for floating }
                { for maximized }
                { catcher }
            </div>
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashMap};

    use api::{BusId, ChainHost, Direction, GlobalId, PluginId, PortId, SessionId};

    use super::{
        Attack, ConfigTarget, DecodedLayout, DockSide, DspView, FIRST_VIEW, GraphFilter, Release,
        ResizeEdges, RoutingFilter, RulesFilter, Section, SettingsTab, WinUi, Window, WindowKind,
        bring_to_front, centered, contained, decode_dock, decode_layout, decode_window,
        dock_insertion_index, dock_window_at, docked_height, encode_dock, encode_layout,
        encode_window, order_in_dock, resized, resized_dock, resized_dock_height, sort_for_render,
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

    /// One window in the shape it is stored in: a `Window` with everything
    /// about it, through its own row and back.
    fn roundtrip(window: &Window) -> Window {
        decode_window(&encode_window(window).unwrap()).unwrap()
    }

    /// A graph window filtered to one port shows something different from one
    /// showing the whole of that side, so the port it is narrowed to has to
    /// survive its row — otherwise a workspace holding both restores two copies
    /// of the same one.
    #[test]
    fn a_window_row_keeps_which_port_a_graph_window_is_showing() {
        for kind in [
            WindowKind::Graph(GraphFilter::side(Direction::Input)),
            WindowKind::Graph(GraphFilter::port(Direction::Input, PortId::new(4))),
        ] {
            let stored = roundtrip(&Window {
                kind,
                ui: window(),
                open: true,
            });

            assert_eq!(stored.kind, kind);
        }
    }

    /// Which part of the graph a routing window shows, and which mixer a mix
    /// window shows: both are what the window *is showing* rather than what it
    /// is, and both have to come back whole. A filter read back wrong is a
    /// window showing somebody else's routes.
    #[test]
    fn a_window_row_keeps_what_it_is_showing() {
        for kind in [
            WindowKind::Mix(FIRST_VIEW),
            WindowKind::Mix(9),
            WindowKind::Rta,
            WindowKind::Settings,
            WindowKind::Config,
            WindowKind::Session,
            WindowKind::Dsp,
            WindowKind::Inspector,
            WindowKind::Sidechains,
            WindowKind::Rules(RulesFilter {
                port: PortId::new(3),
            }),
            WindowKind::Routing(RoutingFilter {
                from: PortId::new(1),
                to: PortId::new(2),
                bus: Some(BusId::new(3)),
            }),
            WindowKind::Plugins(ChainHost::Port { id: PortId::new(7) }),
            WindowKind::Plugins(ChainHost::Bus { id: BusId::new(8) }),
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
            kind: WindowKind::Plugins(ChainHost::Port { id: PortId::new(7) }),
            ui: WinUi {
                floating: false,
                minimized: true,
                dock: DockSide::Left,
                dock_height: Some(420.0),
                sized: true,
                dock_order: 4,
                z: 8,
                ..window()
            },
            open: true,
        });

        assert!(!stored.ui.floating);
        assert!(stored.ui.minimized);
        assert!(stored.ui.sized);
        assert_eq!(stored.ui.dock, DockSide::Left);
        assert_eq!(stored.ui.dock_height, Some(420.0));
        assert_eq!(stored.ui.dock_order, 4);
        assert_eq!(stored.ui.z, 8);
        assert_eq!(stored.ui.width, 600.0);
        assert_eq!(stored.ui.height, 400.0);
    }

    /// Everything a window is *aimed* at, which used to be fields of the layout
    /// on the grounds that there is one of each of those windows. There still
    /// is, but that is a rule the manager keeps by looking rather than a
    /// property of how they are stored — so each answer lives on the window it
    /// belongs to and is written when that window's row is.
    #[test]
    fn a_window_row_keeps_what_it_is_aimed_at() {
        let stored = roundtrip(&Window {
            kind: WindowKind::Settings,
            ui: WinUi {
                settings_tab: SettingsTab::Graph,
                config_target: Some(ConfigTarget::BusInput(BusId::new(3), PortId::new(9))),
                session_target: Some(SessionId::new(7)),
                sidechain_target: Some((ChainHost::Bus { id: BusId::new(2) }, PluginId::new(21))),
                dsp_view: DspView {
                    span: 900,
                    end: Some(4_321),
                },
                rta_attack: Attack::Slow,
                rta_release: Release::Fast,
                selected: Some(PluginId::new(21)),
                section: Some(Section::Band(2)),
                ..window()
            },
            open: true,
        });

        assert_eq!(stored.ui.settings_tab, SettingsTab::Graph);
        assert_eq!(
            stored.ui.config_target,
            Some(ConfigTarget::BusInput(BusId::new(3), PortId::new(9)))
        );
        assert_eq!(stored.ui.session_target, Some(SessionId::new(7)));
        assert_eq!(
            stored.ui.sidechain_target,
            Some((ChainHost::Bus { id: BusId::new(2) }, PluginId::new(21)))
        );
        assert_eq!(
            stored.ui.dsp_view,
            DspView {
                span: 900,
                end: Some(4_321)
            }
        );
        assert_eq!(stored.ui.rta_attack, Attack::Slow);
        assert_eq!(stored.ui.rta_release, Release::Fast);
        assert_eq!(stored.ui.selected, Some(PluginId::new(21)));
        assert_eq!(stored.ui.section, Some(Section::Band(2)));
    }

    /// What an inspecting window has open. These name PipeWire globals rather
    /// than anything livemix hands out, so they are written as the plain numbers
    /// they print as everywhere else.
    #[test]
    fn a_window_row_keeps_what_an_inspecting_window_has_open() {
        let ui = WinUi {
            toggled: BTreeSet::from([GlobalId::new(42), GlobalId::new(7)]),
            expanded: Some(GlobalId::new(91)),
            ..window()
        };

        let payload = encode_window(&Window {
            kind: WindowKind::Inspector,
            ui: ui.clone(),
            open: true,
        })
        .unwrap();

        assert!(
            payload.contains("\"toggled\":[7,42]"),
            "a global is written as anything but the number it prints as: {payload}"
        );

        let stored = decode_window(&payload).unwrap();
        assert_eq!(stored.ui.toggled, ui.toggled);
        assert_eq!(stored.ui.expanded, ui.expanded);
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

    /// A row this build would read wrongly is not read at all — and, being one
    /// row of many, that costs the window it describes rather than the
    /// arrangement around it.
    #[test]
    fn a_window_row_this_build_would_read_wrongly_is_not_read_at_all() {
        let payload = encode_window(&Window {
            kind: WindowKind::Settings,
            ui: window(),
            open: true,
        })
        .unwrap();

        assert!(decode_window(&payload).is_some());
        assert!(decode_window(&payload.replace("\"version\":1", "\"version\":2")).is_none());
        assert!(decode_window("{}").is_none());
    }

    /// Once the windows and the dock widths have rows of their own, `layout`
    /// holds one fact and no values: that this session has been arranged.
    #[test]
    fn the_layout_says_only_that_the_session_has_been_arranged() {
        let payload = encode_layout().unwrap();

        assert!(decode_layout(&payload));

        for absent in ["windows", "dock", "percent"] {
            assert!(
                !payload.contains(absent),
                "{absent} is a row of its own now: {payload}"
            );
        }
    }

    /// A side dock's share, as its own row: a bare number rather than an
    /// envelope around one, and clamped on the way back in against the viewport
    /// it is being read into.
    #[test]
    fn a_dock_row_is_the_number_and_nothing_else() {
        let payload = encode_dock(30.0).unwrap();

        assert_eq!(payload, "30.0");
        assert_eq!(decode_dock(DockSide::Left, &payload), Some(30.0));

        // Nothing usable is the shipped share rather than a refusal: one dock
        // read wrongly is not a reason to give up the arrangement around it.
        assert_eq!(
            decode_dock(DockSide::Left, &encode_dock(f64::NAN).unwrap()),
            Some(super::DEFAULT_DOCK_PERCENT)
        );
        assert_eq!(decode_dock(DockSide::Left, "\"wide\""), None);
    }

    /// A dock width stored in pixels would read as a percentage, and a `600`
    /// read that way is the whole screen. Version 6 is a different shape again:
    /// it no longer holds the windows at all, so an older payload describes an
    /// arrangement that is not stored in one place any more.
    #[test]
    fn a_layout_this_build_would_read_wrongly_is_not_read_at_all() {
        assert!(!decode_layout(
            r#"{"version":1,"windows":[],"dock_width":600.0}"#
        ));
        assert!(!decode_layout(r#"{"version":2,"windows":[]}"#));
        assert!(!decode_layout(r#"{"version":3,"windows":[]}"#));
        assert!(!decode_layout(
            r#"{"version":4,"windows":[],"rta_release":"fast"}"#
        ));
        assert!(!decode_layout(r#"{"version":5,"windows":[]}"#));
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
            WindowKind::Graph(GraphFilter::side(Direction::Input)),
        ] {
            assert!(!id.default_ui().floating);
        }
    }

    /// The centre is for whatever wants the whole of the room: the surface, and
    /// the wide matrices that are read across. Everything else is a panel beside
    /// it — and, being a panel, opens at the height it asks for, where the
    /// surface has none of its own to keep it from filling the dock.
    #[test]
    fn the_centre_takes_the_surface_and_the_matrices() {
        for id in [
            WindowKind::Mix(FIRST_VIEW),
            WindowKind::Routing(RoutingFilter::default()),
            WindowKind::Graph(GraphFilter::side(Direction::Input)),
            WindowKind::Graph(GraphFilter::side(Direction::Output)),
        ] {
            assert_eq!(id.default_ui().dock, DockSide::Center);
        }

        assert_eq!(WindowKind::Mix(FIRST_VIEW).default_ui().dock_height, None);

        for id in [WindowKind::Rta, WindowKind::Settings] {
            assert_eq!(id.default_ui().dock, DockSide::Right);
            assert!(
                id.default_ui().dock_height.is_some(),
                "a panel opens at the height it asks for, not at a share of \
                 whatever its neighbours happen to be using"
            );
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

    /// Every key in the payload is kebab-case, which is the one thing about it
    /// that cannot be seen from the types: `serde` is spelling these, and a
    /// field added without the rename on the container would go out in Rust's
    /// spelling and be read back by nothing.
    #[test]
    fn a_stored_window_spells_its_keys_in_kebab_case() {
        let payload = encode_window(&Window {
            kind: WindowKind::Settings,
            ui: WinUi {
                settings_tab: SettingsTab::Graph,
                dock_order: 2,
                rta_attack: Attack::Medium,
                rta_release: Release::Medium,
                ..WindowKind::Settings.default_ui()
            },
            open: true,
        })
        .unwrap();

        for key in [
            "rta-attack",
            "rta-release",
            "dsp-view",
            "settings-tab",
            "dock-order",
            "dock-height",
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
        // A drag of a tenth of the screen moves the share by ten points.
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

    /// The share is the stored quantity, so the same number means a narrower
    /// dock on a narrower screen without anything having to be recalculated —
    /// only the pixel bounds are re-checked.
    #[test]
    fn a_stored_share_survives_a_resize_and_only_the_bounds_are_re_applied() {
        assert_eq!(resized_dock(DockSide::Right, 30.0, 0.0, 1920.0), 30.0);
        assert_eq!(resized_dock(DockSide::Right, 30.0, 0.0, 1280.0), 30.0);
        assert_eq!(
            resized_dock(DockSide::Right, 30.0, 0.0, 800.0),
            320.0 / 800.0 * 100.0
        );
    }

    /// The centre is where whatever needs the room goes, so nothing in it is
    /// ever drawn at less than all of it — but a height it was given at the side
    /// is still there when it goes back.
    #[test]
    fn nothing_in_the_centre_is_drawn_at_a_height_of_its_own() {
        let sized = WinUi {
            floating: false,
            dock_height: Some(420.0),
            ..WinUi::default()
        };

        assert_eq!(docked_height(&sized), Some(420.0));

        assert_eq!(
            docked_height(&WinUi {
                dock: DockSide::Center,
                ..sized.clone()
            }),
            None
        );

        assert_eq!(
            docked_height(&WinUi {
                floating: true,
                ..sized
            }),
            None
        );
    }

    #[test]
    fn a_docked_window_is_given_a_height_from_its_bottom_edge() {
        assert_eq!(resized_dock_height(300.0, 120.0, 1080.0), 420.0);
        assert_eq!(
            resized_dock_height(300.0, -1000.0, 1080.0),
            super::MIN_DOCK_HEIGHT
        );
        assert_eq!(resized_dock_height(300.0, 5000.0, 1080.0), 1080.0);
    }

    /// A floating window is placed against the viewport, and its titlebar is the
    /// only thing that can move it, so one left off the edge by a resize is not
    /// merely hidden — it can never be reached again.
    #[test]
    fn shrinking_the_viewport_pushes_a_floating_window_back_into_it() {
        let ui = contained(
            WinUi {
                floating: true,
                x: 1500.0,
                y: 900.0,
                width: 600.0,
                height: 400.0,
                ..WinUi::default()
            },
            (800.0, 600.0),
        );

        assert_eq!((ui.x, ui.y), (200.0, 200.0));
        assert_eq!((ui.width, ui.height), (600.0, 400.0));

        // A viewport smaller than the window takes the window with it.
        let ui = contained(ui, (400.0, 300.0));
        assert_eq!((ui.x, ui.y), (0.0, 0.0));
        assert_eq!((ui.width, ui.height), (400.0, 300.0));
    }

    /// Popping out puts a window in the middle of the screen at the size it asks
    /// for — but never over a size that was set by hand.
    #[test]
    fn popping_out_centres_the_window_and_uses_its_hint_until_one_is_set_by_hand() {
        let ui = centered(WinUi::default(), (800.0, 600.0), (1920.0, 1080.0));

        assert_eq!((ui.width, ui.height), (800.0, 600.0));
        assert_eq!((ui.x, ui.y), (560.0, 240.0));
        assert!(ui.floating);

        let ui = centered(
            WinUi {
                sized: true,
                width: 500.0,
                height: 300.0,
                ..WinUi::default()
            },
            (800.0, 600.0),
            (1920.0, 1080.0),
        );

        assert_eq!((ui.width, ui.height), (500.0, 300.0));
        assert_eq!((ui.x, ui.y), (710.0, 390.0));
    }

    /// A window dragged out of the centre was filling the workspace, so the box
    /// it asks for is the whole screen. Floating it at that size covers
    /// everything it was pulled off — including the surface it would be aimed
    /// back at — and reads as nothing having happened.
    #[test]
    fn a_window_pulled_out_of_the_centre_never_arrives_filling_the_screen() {
        let ui = centered(WinUi::default(), (1920.0, 1080.0), (1920.0, 1080.0));

        assert_eq!((ui.width, ui.height), (1440.0, 810.0));
        assert_eq!((ui.x, ui.y), (240.0, 135.0));
    }

    /// The cap is on the *hint*, not on the window: a size set by hand is the
    /// answer rather than a guess, and is kept whatever it is.
    #[test]
    fn a_size_set_by_hand_is_never_capped() {
        let ui = centered(
            WinUi {
                sized: true,
                width: 1900.0,
                height: 1000.0,
                ..WinUi::default()
            },
            (400.0, 300.0),
            (1920.0, 1080.0),
        );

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
                WindowKind::Plugins(ChainHost::Port { id: PortId::new(7) }),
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
                WindowKind::Plugins(ChainHost::Port { id: PortId::new(7) }),
                WinUi {
                    dock_order: 0,
                    minimized: true,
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

    #[test]
    fn minimizing_a_floating_window_appends_without_losing_its_geometry() {
        let first = api::WindowId::new(1);
        let minimized = api::WindowId::new(2);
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
            placed(
                1,
                WindowKind::Rta,
                WinUi {
                    floating: false,
                    dock_order: 4,
                    ..window()
                },
            ),
            placed(
                2,
                WindowKind::Plugins(ChainHost::Port { id: PortId::new(7) }),
                floating.clone(),
            ),
        ]);

        order_in_dock(&mut windows, DockSide::Right, vec![first], minimized, 1);

        assert_eq!(windows[&first].ui.dock_order, 0);
        assert_eq!(windows[&minimized].ui.dock_order, 1);
        assert_eq!(
            windows[&minimized].ui,
            WinUi {
                dock_order: 1,
                ..floating
            }
        );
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
                WindowKind::Plugins(ChainHost::Port { id: PortId::new(7) }),
                WinUi {
                    floating: true,
                    dock_order: 30,
                    ..window()
                },
            ),
            placed(
                3,
                WindowKind::Plugins(ChainHost::Port { id: PortId::new(8) }),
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
            vec![first, last],
            inserted,
            1,
        );

        assert_eq!(windows[&first].ui.dock_order, 0);
        assert_eq!(windows[&inserted].ui.dock_order, 1);
        assert_eq!(windows[&last].ui.dock_order, 2);
        assert!(!windows[&inserted].ui.floating);
    }

    /// Dropping into the other dock is a move, not a copy: the window is what
    /// carries which dock it is in, so the drop has to write it.
    #[test]
    fn dropping_into_a_dock_moves_the_window_to_that_side() {
        let rta = api::WindowId::new(1);
        let mut windows = HashMap::from([placed(1, WindowKind::Rta, window())]);

        dock_window_at(&mut windows, DockSide::Left, Vec::new(), rta, 0);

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
