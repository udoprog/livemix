//! A small window manager for the app's workspace, modelled on the X32's
//! on-screen display area.
//!
//! This is the whole of the surface below the status bar. There is no router
//! and no page beneath it: everything livemix shows is a window here, which is
//! why what an address used to name a window's own identity names instead —
//! [`WindowId::Routing`] carries its filter, so two of them can be open on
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
    Attack, Config, ConfigTarget, Dsp, DspView, FIRST_VIEW, GraphLinks, Inspector, MeterConfig,
    Mix, MixView, MixViewId, Plugins, Release, Routing, Rta, Rules, Section, SessionConfig,
    Settings, SettingsTab, SidechainsWindow,
};
use crate::error::{Error, ErrorSink, Message};
use crate::l10n::{L10n, args};
use crate::state::{Change, Global, Listener};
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
pub(crate) enum WindowId {
    /// One mixing surface. There may be several, each a saved arrangement of
    /// the same mixer, so which one is part of the window's identity.
    Mix(MixViewId),
    /// The realtime analyzer.
    Rta,
    /// The plugin chains of one host.
    Plugins(ChainHost),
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
    /// Aimed rather than identified, exactly like [`WindowId::Config`] and for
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

const LAYOUT_KEY: &str = "layout";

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
const LAYOUT_VERSION: u32 = 5;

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
    /// Open it on one particular effect.
    ShowPlugin(PluginId),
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
    Retarget(WindowId),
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
    open: Rc<BTreeSet<WindowId>>,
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
    retarget: Option<(WindowId, WindowId)>,
    /// The window the last press asked to *see*, whether or not that press was
    /// what opened it.
    ///
    /// Being open is not the same as being looked at. In the centre the windows
    /// take turns and only the front one is drawn, so a press naming one that is
    /// already open behind another did nothing at all until this said which one
    /// had been asked for.
    shown: Option<WindowId>,
    press: Callback<(WindowId, Press)>,
    set: Callback<Rc<BTreeSet<WindowId>>>,
}

impl OpenWindows {
    pub(crate) fn new(
        open: Rc<BTreeSet<WindowId>>,
        revision: u64,
        config: Option<ConfigTarget>,
        session: Option<SessionId>,
        inspect: Option<(GlobalId, u64)>,
        retarget: Option<(WindowId, WindowId)>,
        shown: Option<WindowId>,
        press: Callback<(WindowId, Press)>,
        set: Callback<Rc<BTreeSet<WindowId>>>,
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
    fn asked_for(&self) -> Option<WindowId> {
        self.shown
    }

    /// Make any press on a window, for a caller that already knows which.
    #[inline]
    fn press(&self, id: WindowId, press: Press) {
        self.press.emit((id, press));
    }

    /// Replace one window with another, in its place. See [`Press::Retarget`].
    #[inline]
    pub(crate) fn retarget(&self, from: WindowId, to: WindowId) {
        if from != to {
            self.press.emit((from, Press::Retarget(to)));
        }
    }

    /// What the last press replaced, for whoever has to move the box.
    #[inline]
    fn retargeted(&self) -> Option<(WindowId, WindowId)> {
        self.retarget
    }

    /// Open a window, or close it if it is already open.
    #[inline]
    pub(crate) fn toggle_window(&self, id: WindowId) {
        self.press.emit((id, Press::Toggle));
    }

    /// Open a window, whatever it was doing.
    #[inline]
    pub(crate) fn show(&self, id: WindowId) {
        self.press.emit((id, Press::Show));
    }

    /// Put a window away. See [`Press::Close`].
    #[inline]
    pub(crate) fn close(&self, id: WindowId) {
        self.press.emit((id, Press::Close));
    }

    /// Open the window for a host, or close it if it is already open.
    #[inline]
    pub(crate) fn toggle(&self, host: ChainHost) {
        self.toggle_window(WindowId::Plugins(host));
    }

    /// Open the window for a host on one particular effect.
    #[inline]
    pub(crate) fn open_at(&self, host: ChainHost, plugin_id: PluginId) {
        self.press
            .emit((WindowId::Plugins(host), Press::ShowPlugin(plugin_id)));
    }

    /// Show the routes through one part of the graph.
    #[inline]
    pub(crate) fn show_routing(&self, filter: RoutingFilter) {
        self.show(WindowId::Routing(filter));
    }

    /// Aim the edit window at one strip, opening it if it is not up.
    ///
    /// Opens rather than toggles, like every press that names what to look at:
    /// pressing the cog on a *different* strip while the window is up is asking
    /// to edit that one, not asking for the window to go away.
    #[inline]
    pub(crate) fn edit(&self, target: ConfigTarget) {
        self.press
            .emit((WindowId::Config, Press::ShowConfig(target)));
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
            .emit((WindowId::Session, Press::ShowSession(session_id)));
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
        self.press(WindowId::Inspector, Press::Inspect(id));
    }

    /// What the inspector was last asked to show.
    #[inline]
    fn inspecting(&self) -> Option<(GlobalId, u64)> {
        self.inspect
    }

    #[inline]
    pub(crate) fn is_open(&self, host: ChainHost) -> bool {
        self.open.contains(&WindowId::Plugins(host))
    }

    #[inline]
    pub(crate) fn contains(&self, id: WindowId) -> bool {
        self.open.contains(&id)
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
    /// Where a window starts life, and the box it is given the first time it is
    /// popped out. A settings page is paragraphs of explanation where an
    /// analyzer is a graph, so one size for all of them is wrong for at least
    /// one of them.
    fn default_ui(self) -> WinUi {
        let (width, height) = match self {
            WindowId::Settings => (768.0, 672.0),
            WindowId::Config => (520.0, 640.0),
            WindowId::Session => (480.0, 560.0),
            WindowId::Dsp => (480.0, 640.0),
            WindowId::Mix(_) => (1024.0, 720.0),
            WindowId::Routing(_) | WindowId::Graph(_) | WindowId::Sidechains => (1024.0, 640.0),
            // Wide enough for a rule and the ports it matches without either
            // wrapping: a rule is read as one line, and so is a match.
            WindowId::Rules(_) => (640.0, 640.0),
            // Taller than it is wide: it is a list read down, and a property
            // value is a line of text that would rather wrap than be cut.
            WindowId::Inspector => (560.0, 720.0),
            WindowId::Rta | WindowId::Plugins(_) => (672.0, 608.0),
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
            WindowId::Mix(view) => format!("mix:{view}"),
            WindowId::Rta => "rta".to_owned(),
            WindowId::Sidechains => "sidechains".to_owned(),
            WindowId::Settings => "settings".to_owned(),
            WindowId::Config => "config".to_owned(),
            WindowId::Session => "session".to_owned(),
            WindowId::Rules(rules) => format!("rules:{}", rules.port),
            WindowId::Inspector => "inspector".to_owned(),
            WindowId::Dsp => "dsp".to_owned(),
            WindowId::Graph(graph) => format!(
                "graph:{}:{}",
                match graph.direction {
                    Direction::Input => "in",
                    Direction::Output => "out",
                },
                graph.port,
            ),
            WindowId::Routing(filter) => format!(
                "routing:{}:{}:{}",
                filter.from,
                filter.to,
                match filter.bus {
                    Some(bus) => bus.to_string(),
                    None => String::new(),
                },
            ),
            WindowId::Plugins(ChainHost::Port { id }) => format!("plugins:port:{id}"),
            WindowId::Plugins(ChainHost::Bus { id }) => format!("plugins:bus:{id}"),
        }
    }

    /// The same window showing everything, when this one is showing a part.
    ///
    /// `None` for a window that is not filtered — either because it already
    /// shows all of what it is about, or because it has nothing to filter.
    fn unfiltered(self) -> Option<Self> {
        match self {
            WindowId::Routing(filter) if filter != RoutingFilter::default() => {
                Some(WindowId::Routing(RoutingFilter::default()))
            }
            WindowId::Rules(rules) if !rules.port.is_empty() => {
                Some(WindowId::Rules(RulesFilter::default()))
            }
            WindowId::Graph(graph) if !graph.port.is_empty() => {
                Some(WindowId::Graph(GraphFilter::side(graph.direction)))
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
            WindowId::Mix(_) | WindowId::Routing(_) | WindowId::Graph(_) | WindowId::Sidechains => {
                DockSide::Center
            }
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
            WindowId::Mix(_) => None,
            WindowId::Settings => Some(560.0),
            WindowId::Config => Some(560.0),
            WindowId::Session => Some(440.0),
            WindowId::Rules(_) => Some(560.0),
            WindowId::Inspector => Some(560.0),
            // Tall enough for the headroom bar, the cycle times and the
            // counters at once: it is read as one reading, and a panel that
            // showed two thirds of it would be scrolled every time it is
            // glanced at.
            WindowId::Dsp => Some(560.0),
            WindowId::Rta => Some(440.0),
            WindowId::Plugins(_) => Some(520.0),
            WindowId::Routing(_) | WindowId::Graph(_) | WindowId::Sidechains => Some(560.0),
        }
    }

    /// The icon this window wears wherever it is named: in its own titlebar, on
    /// its tab, and on the status bar button that opens it.
    ///
    /// One answer rather than three, so the button you press and the thing that
    /// appears cannot come to wear different pictures.
    pub(crate) fn icon(self) -> &'static str {
        match self {
            WindowId::Mix(_) => "adjustments-vertical",
            WindowId::Rta => "chart-bar",
            WindowId::Config => "adjustments-vertical",
            // The same chip the status bar's indicator wears, which is the
            // button that opens this.
            WindowId::Dsp => "cpu-chip",
            // A session is a name and a pair of colours before it is anything
            // else, which is what an identity card says.
            WindowId::Session => "identification",
            // A rule is what makes the connection, which is what the cells it
            // holds in the patchbay wear too.
            WindowId::Rules(_) => "bolt",
            // What this is *for* is reading a graph object's properties, and a
            // list is what it draws.
            WindowId::Inspector => "list-bullet",
            WindowId::Plugins(_) => "puzzle-piece",
            WindowId::Routing(_) => "arrows-right-left",
            WindowId::Sidechains => "arrow-turn-down-right",
            WindowId::Graph(graph) => match graph.direction {
                Direction::Input => "arrow-right-end-on-rectangle",
                Direction::Output => "arrow-right-start-on-rectangle",
            },
            WindowId::Settings => "cog-6-tooth",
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
            WindowId::Mix(_) => l10n.text("window-mix"),
            WindowId::Rta => l10n.text("window-rta"),
            WindowId::Sidechains => l10n.text("window-sidechains"),
            WindowId::Settings => l10n.text("window-settings"),
            WindowId::Config => l10n.text("window-config"),
            WindowId::Dsp => l10n.text("window-dsp"),
            WindowId::Session => l10n.text("window-session"),
            WindowId::Inspector => l10n.text("window-inspector"),
            // Named after the port it is showing, the way the links window is:
            // that is what tells two of them apart.
            WindowId::Rules(rules) => {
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
            WindowId::Graph(graph) => {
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
            WindowId::Routing(filter) => {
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
        }
    }
}

/// JSON envelope stored under the database's `layout` config key.
///
/// Kebab-case, like every key livemix stores and every enum already spelled that
/// way here. Declared on the type rather than field by field so that a field
/// added later is spelled the same as the ones beside it without anybody having
/// to remember.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct StoredLayout {
    version: u32,
    #[serde(default)]
    rta_attack: Attack,
    #[serde(default)]
    rta_release: Release,
    /// What stretch of its history the DSP chart is showing, and how much of it
    /// at a time. Here for the same reason the analyzer's ballistics are: it is
    /// how a panel has been set up to be read, and two people in one session
    /// looking into the same stumble should be looking at the same minute of it.
    #[serde(default)]
    dsp_view: DspView,
    /// Each side dock's share of the viewport, as a percentage. Independent of
    /// each other: the centre is what they leave over, so neither side is ever
    /// defined in terms of the other.
    #[serde(default = "default_dock_percent")]
    left_dock_percent: f64,
    #[serde(default = "default_dock_percent")]
    right_dock_percent: f64,
    /// The settings page on show. Here rather than in the settings window
    /// itself because a session is meant to put the surface back exactly as it
    /// was left, and because two clients in one session should be reading the
    /// same page as each other.
    #[serde(default)]
    settings_tab: SettingsTab,
    /// The strip the edit window is aimed at. A layout-level field rather than
    /// one on the window, because there is one edit window — the same reason
    /// `settings_tab` is here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    config_target: Option<StoredConfigTarget>,
    /// The session the session window is naming. Beside `config_target` for the
    /// same reason it is here: one window, so one field, and a session puts back
    /// what it was showing. A plain identifier, since a session is named by one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session_target: Option<String>,
    /// The sidechain link the keying window is showing the settings of. Beside
    /// the other two for the same reason: there is one of that window as well.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sidechain_target: Option<StoredSidechainTarget>,
    windows: Vec<StoredWindow>,
}

/// The edit window's aim, as stored.
///
/// A kind and up to two identifiers rather than one string, for the same reason
/// [`StoredFilter`] is shaped that way: what is being edited is named by what it
/// is, and a route is named by both ends of it.
#[derive(Debug, Serialize, Deserialize)]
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
#[derive(Debug, Serialize, Deserialize)]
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
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct StoredFilter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct StoredWindow {
    kind: StoredWindowKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    /// Which part of the graph a routing window is showing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    filter: Option<StoredFilter>,
    /// Which port a graph links window is showing, if it is showing one rather
    /// than the whole of its side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    port: Option<String>,
    /// Whether a window that is opened by a press is open. The RTA's presence
    /// remains derived from whether any mixer strip has analysis enabled and
    /// the mixer is simply always there, so those two are the windows this says
    /// nothing about.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    open: bool,
    floating: bool,
    #[serde(default)]
    dock: DockSide,
    minimized: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    maximized: bool,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    sized: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dock_height: Option<f64>,
    #[serde(default)]
    dock_order: u32,
    z: u32,
    /// The effect a plugin window is editing. See [`WinUi::selected`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selected: Option<String>,
    /// Which of that effect's sections is being worked on, when it has any. See
    /// [`WinUi::section`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    section: Option<StoredSection>,
    /// What an inspecting window has open. See [`WinUi::toggled`].
    ///
    /// Plain numbers rather than the strings the other identifiers are written
    /// as, because that is what a PipeWire global *is*: it prints as one
    /// everywhere else — `pw-dump`, the inspector's own rows — and a stored
    /// arrangement that can be read against those by eye is worth more than one
    /// spelled like the ids livemix hands out itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    toggled: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expanded: Option<u32>,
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
    fn from_ui(id: WindowId, ui: WinUi, open: bool) -> Self {
        let mut filter = None;
        let mut port = None;

        let (kind, id) = match id {
            WindowId::Mix(view) => (StoredWindowKind::Mix, Some(view.to_string())),
            WindowId::Rta => (StoredWindowKind::Rta, None),
            WindowId::Sidechains => (StoredWindowKind::Sidechains, None),
            WindowId::Settings => (StoredWindowKind::Settings, None),
            WindowId::Config => (StoredWindowKind::Config, None),
            WindowId::Dsp => (StoredWindowKind::Dsp, None),
            WindowId::Session => (StoredWindowKind::Session, None),
            WindowId::Inspector => (StoredWindowKind::Inspector, None),
            WindowId::Rules(rules) => {
                port = (!rules.port.is_empty()).then(|| rules.port.to_string());
                (StoredWindowKind::Rules, None)
            }
            WindowId::Graph(graph) => {
                port = (!graph.port.is_empty()).then(|| graph.port.to_string());

                match graph.direction {
                    Direction::Input => (StoredWindowKind::GraphInputs, None),
                    Direction::Output => (StoredWindowKind::GraphOutputs, None),
                }
            }
            WindowId::Routing(routing) => {
                filter = Some(StoredFilter::from_filter(routing));
                (StoredWindowKind::Routing, None)
            }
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
        }
    }

    fn into_ui(self) -> Option<(WindowId, WinUi, bool)> {
        let open = self.open;
        let id = match self.kind {
            // A stored mixer whose number does not parse is the default one,
            // which always exists, rather than a window that fails the load.
            StoredWindowKind::Mix => WindowId::Mix(
                self.id
                    .as_deref()
                    .and_then(|id| id.parse().ok())
                    .unwrap_or(FIRST_VIEW),
            ),
            StoredWindowKind::Rta => WindowId::Rta,
            StoredWindowKind::Sidechains => WindowId::Sidechains,
            StoredWindowKind::Settings => WindowId::Settings,
            StoredWindowKind::Config => WindowId::Config,
            StoredWindowKind::Dsp => WindowId::Dsp,
            StoredWindowKind::Session => WindowId::Session,
            StoredWindowKind::Inspector => WindowId::Inspector,
            StoredWindowKind::Rules => WindowId::Rules(RulesFilter {
                port: self.port.and_then(|id| id.parse().ok()).unwrap_or_default(),
            }),
            // An identifier that no longer parses leaves the window showing the
            // whole side rather than failing the load; see `StoredFilter`.
            StoredWindowKind::GraphInputs => WindowId::Graph(GraphFilter {
                direction: Direction::Input,
                port: self.port.and_then(|id| id.parse().ok()).unwrap_or_default(),
            }),
            StoredWindowKind::GraphOutputs => WindowId::Graph(GraphFilter {
                direction: Direction::Output,
                port: self.port.and_then(|id| id.parse().ok()).unwrap_or_default(),
            }),
            StoredWindowKind::Routing => {
                WindowId::Routing(self.filter.unwrap_or_default().into_filter())
            }
            StoredWindowKind::PortPlugins => {
                let id = self.id?.parse().ok()?;
                WindowId::Plugins(ChainHost::Port { id })
            }
            StoredWindowKind::BusPlugins => {
                let id = self.id?.parse().ok()?;
                WindowId::Plugins(ChainHost::Bus { id })
            }
        };

        let default = id.default_ui();
        let viewport = viewport_size();

        Some((
            id,
            contained(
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
                },
                viewport,
            ),
            open,
        ))
    }
}

/// A layout as it is applied. Its default is the surface as it ships, which is
/// what a session that has never been arranged is showing, and what the reset
/// button puts back.
#[derive(Debug, PartialEq)]
struct DecodedLayout {
    windows: HashMap<WindowId, WinUi>,
    open: BTreeSet<WindowId>,
    rta_attack: Attack,
    rta_release: Release,
    dsp_view: DspView,
    /// The share of the viewport each side dock has, indexed by
    /// [`DockSide::width_index`].
    dock_widths: [f64; 2],
    settings_tab: SettingsTab,
    config_target: Option<ConfigTarget>,
    session_target: Option<SessionId>,
    sidechain_target: Option<(ChainHost, PluginId)>,
}

impl Default for DecodedLayout {
    fn default() -> Self {
        Self {
            windows: HashMap::new(),
            // One mixer, which is what a surface nobody has arranged yet should
            // be. It is opened rather than assumed, because it can be closed
            // like any other window; the status bar is where another comes from.
            open: BTreeSet::from([WindowId::Mix(FIRST_VIEW)]),
            rta_attack: Attack::default(),
            rta_release: Release::default(),
            dsp_view: DspView::default(),
            dock_widths: [DEFAULT_DOCK_PERCENT; 2],
            settings_tab: SettingsTab::default(),
            config_target: None,
            session_target: None,
            sidechain_target: None,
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
    id: WindowId,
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
    id: WindowId,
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

fn default_dock_percent() -> f64 {
    DEFAULT_DOCK_PERCENT
}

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
    let dock_widths = [
        (DockSide::Left, layout.left_dock_percent),
        (DockSide::Right, layout.right_dock_percent),
    ]
    .map(|(side, percent)| {
        let percent = finite_or(percent, DEFAULT_DOCK_PERCENT);
        resized_dock(side, percent, 0.0, viewport_width)
    });

    Some(DecodedLayout {
        windows,
        open,
        rta_attack: layout.rta_attack,
        rta_release: layout.rta_release,
        dsp_view: layout.dsp_view,
        dock_widths,
        settings_tab: layout.settings_tab,
        config_target: layout
            .config_target
            .and_then(StoredConfigTarget::into_target),
        // An identifier that no longer parses leaves the window aimed at
        // nothing, which it already knows how to say; see `StoredFilter`.
        session_target: layout
            .session_target
            .and_then(|id| id.parse::<SessionId>().ok()),
        sidechain_target: layout
            .sidechain_target
            .and_then(StoredSidechainTarget::into_target),
    })
}

fn encode_layout(
    windows: &HashMap<WindowId, WinUi>,
    open: &BTreeSet<WindowId>,
    rta_attack: Attack,
    rta_release: Release,
    dsp_view: DspView,
    dock_widths: [f64; 2],
    settings_tab: SettingsTab,
    config_target: Option<ConfigTarget>,
    session_target: Option<SessionId>,
    sidechain_target: Option<(ChainHost, PluginId)>,
) -> Result<String, serde_json::Error> {
    let mut entries = windows
        .iter()
        .map(|(&id, ui)| (id, ui.clone()))
        .collect::<Vec<_>>();

    // A newly opened window may not have geometry yet. Include it with the
    // default docked geometry so one press of FX or Settings is enough to save
    // it.
    entries.extend(
        open.iter()
            .copied()
            .filter(|id| !windows.contains_key(id))
            .map(|id| (id, id.default_ui())),
    );
    entries.sort_by_key(|(id, _)| *id);

    serde_json::to_string(&StoredLayout {
        version: LAYOUT_VERSION,
        rta_attack,
        rta_release,
        dsp_view,
        left_dock_percent: dock_widths[0],
        right_dock_percent: dock_widths[1],
        settings_tab,
        config_target: config_target.map(StoredConfigTarget::from_target),
        session_target: session_target.map(|id| id.to_string()),
        sidechain_target: sidechain_target.map(StoredSidechainTarget::from_target),
        windows: entries
            .into_iter()
            .map(|(id, ui)| {
                // The analyzer and the mixer are the windows whose presence is
                // not a matter of opening — one follows what is being analyzed
                // and the other is simply always there — so neither is ever
                // recorded as open however it was last left.
                let is_open = !derived_presence(id) && open.contains(&id);
                StoredWindow::from_ui(id, ui, is_open)
            })
            .collect(),
    })
}

/// Whether a window is on screen because something else says so, rather than
/// because it was opened. Such a window's presence is never stored: the layout
/// would be answering a question that is not its to answer.
///
/// Only the analyzer, which follows whether anything is being analyzed. The
/// mixer used to be here too, back when there was exactly one of it and it was
/// simply always on screen. Now that there are several and any of them can be
/// closed, which mixers are up is precisely what the layout is for.
fn derived_presence(id: WindowId) -> bool {
    matches!(id, WindowId::Rta)
}

/// Put `id` after every known window and compact existing z values so repeated
/// clicks cannot grow the CSS z-index without bound.
fn bring_to_front(windows: &mut HashMap<WindowId, WinUi>, id: WindowId) -> bool {
    let before = windows.clone();
    let selected = windows.remove(&id).unwrap_or_else(|| id.default_ui());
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

/// The entry for `id`, created from the window's own defaults rather than from
/// one shared default: which dock a window belongs in and how big it wants to
/// be are properties of the window, and a map entry conjured without them would
/// put the mixer in the panel dock.
fn entry(windows: &mut HashMap<WindowId, WinUi>, id: WindowId) -> &mut WinUi {
    windows.entry(id).or_insert_with(|| id.default_ui())
}

/// Put `id` at `index` in `side` and compact the order of every window
/// represented in that dock. `docked` must contain the other residents of that
/// dock in their current order.
fn order_in_dock(
    windows: &mut HashMap<WindowId, WinUi>,
    side: DockSide,
    mut docked: Vec<WindowId>,
    id: WindowId,
    index: usize,
) {
    docked.retain(|window_id| *window_id != id);
    let index = index.min(docked.len());
    docked.insert(index, id);

    for (dock_order, window_id) in docked.into_iter().enumerate() {
        let ui = entry(windows, window_id);
        ui.dock = side;
        ui.dock_order = dock_order as u32;
    }
}

/// Dock `id` at `index` in `side` and expand it there.
fn dock_window_at(
    windows: &mut HashMap<WindowId, WinUi>,
    side: DockSide,
    docked: Vec<WindowId>,
    id: WindowId,
    index: usize,
) {
    order_in_dock(windows, side, docked, id, index);
    let ui = entry(windows, id);
    ui.floating = false;
    ui.minimized = false;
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
    SelectSection(ChainHost, Option<Section>),
    /// Remember what an inspecting window has open: which rows are toggled out
    /// of their default, and which node group has its links expanded.
    SetToggled(WindowId, Rc<BTreeSet<GlobalId>>),
    SetExpanded(WindowId, Option<GlobalId>),
    /// Remember which sidechain link the keying window is showing.
    SelectSidechain(Option<(ChainHost, PluginId)>),
    /// Replace one window with another, in its place. See [`Press::Retarget`].
    Retarget(WindowId, WindowId),
    /// Any press this manager makes on a window, forwarded as-is.
    Press(WindowId, Press),
    /// Open or dismiss the confirmation for deleting what the edit window is
    /// aimed at.
    ArmRemove(bool),
    /// Delete what the edit window is aimed at, having been asked twice.
    RemoveTarget,
    /// A press that was handled by being ignored — a middle click on a tab,
    /// which must not become a drag.
    Nothing,
    /// Toggle a window between docked and floating.
    ToggleFloat(WindowId),
    /// Put a window above the other floating windows.
    Focus(WindowId),
    /// Fill the workspace with one window, or put it back where it was.
    ToggleMaximize(WindowId),
    /// Collapse a window into a title at its position in the dock.
    Minimize(WindowId),
    /// Expand a window from its title in the dock.
    Restore(WindowId),
    /// Persist the main analyzer's rising-bar speed.
    SetRtaAttack(Attack),
    /// Persist the main analyzer's falling-bar speed.
    SetRtaRelease(Release),
    /// Persist what stretch of its history the DSP chart is showing.
    SetDspView(DspView),
    /// Begin dragging a window from its titlebar or its tab. Docked windows pop
    /// out first.
    DragStart(WindowId, DragFrom, MouseEvent),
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
    /// Begin resizing a side dock from its inner edge.
    DockResizeStart(DockSide, MouseEvent),
    /// Put the whole arrangement back to what it ships as.
    ResetLayout,
    /// Update the dock width during an edge drag.
    DockResizeMove(MouseEvent),
    /// Finish resizing the dock and persist its width.
    DockResizeEnd,
    /// Begin resizing a docked window from its bottom edge.
    DockHeightStart(WindowId, MouseEvent),
    /// Update the docked window's height during an edge drag.
    DockHeightMove(MouseEvent),
    /// Finish resizing a docked window and persist its height.
    DockHeightEnd,
    /// Close a window. For the RTA this disables analysis on every target,
    /// which is what makes the (auto-shown) window go away.
    Close(WindowId),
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
    _config: Listener<Change<String>>,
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
    /// Which settings page is on show, stored in the layout so that it is the
    /// session's choice rather than this browser's.
    settings_tab: SettingsTab,
    /// Which strip the one edit window is aimed at. Stored in the layout for the
    /// same reason as the settings page: it is what that window is *showing*,
    /// and a session is meant to put the surface back as it was left.
    config_target: Option<ConfigTarget>,
    /// Which session the one session window is naming, stored for the reason
    /// `config_target` is.
    session_target: Option<SessionId>,
    /// Which sidechain link the one keying window is showing beneath its grid,
    /// stored for the reason the other two are. It is chosen inside that window
    /// rather than by a press elsewhere, so it arrives back here through a
    /// callback, exactly as an effects window reports which slot it is editing.
    sidechain_target: Option<(ChainHost, PluginId)>,
    /// Whether the edit window is asking whether to delete what it is aimed at.
    /// Never stored: a question in flight is not part of an arrangement.
    confirm_remove: bool,
    /// The button that question hangs off, measured to place the menu.
    remove_anchor: NodeRef,
    /// Held for as long as the manager is on screen; see [`ViewportListener`].
    viewport_listener: Option<ViewportListener>,
    /// Placement state per window, created lazily on first interaction.
    windows: HashMap<WindowId, WinUi>,
    /// DOM roots used to measure a window's docked box.
    window_refs: RefCell<HashMap<WindowId, NodeRef>>,
    /// The centre's tabs, used to measure where across the row a drop lands.
    tab_refs: RefCell<HashMap<WindowId, NodeRef>>,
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
    /// The same, for the section beside the slot. Keyed by host for the same
    /// reason and memoised for the same one.
    plugin_sections: RefCell<HashMap<ChainHost, Callback<Option<Section>>>>,
    /// The same again, for what an inspecting window has open. Keyed by window
    /// rather than by host: there is one inspector, but a links window per part
    /// of the graph, and each has its own answer.
    window_toggled: RefCell<HashMap<WindowId, Callback<Rc<BTreeSet<GlobalId>>>>>,
    window_expanded: RefCell<HashMap<WindowId, Callback<Option<GlobalId>>>>,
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
    /// The current titlebar drag, if any.
    drag: Option<Drag>,
    /// Dock and insertion position offered during the current drag.
    dock_target: Option<(DockSide, usize)>,
    /// Display ballistics shared with the main RTA and stored in the layout.
    rta_attack: Attack,
    rta_release: Release,
    /// What the DSP chart is showing, stored in the layout for the same reason
    /// those are: it is how the panel has been set up to be read, and a session
    /// is what two people looking at one machine have in common.
    dsp_view: DspView,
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

    /// The placement for a window, or the window's own default if untouched.
    fn ui(&self, id: WindowId) -> WinUi {
        self.windows
            .get(&id)
            .cloned()
            .unwrap_or_else(|| id.default_ui())
    }

    fn window_ref(&self, id: WindowId) -> NodeRef {
        self.window_refs.borrow_mut().entry(id).or_default().clone()
    }

    fn tab_ref(&self, id: WindowId) -> NodeRef {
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
    fn plugin_section(&self, ctx: &Context<Self>, host: ChainHost) -> Callback<Option<Section>> {
        self.plugin_sections
            .borrow_mut()
            .entry(host)
            .or_insert_with(|| {
                ctx.link()
                    .callback(move |section| Msg::SelectSection(host, section))
            })
            .clone()
    }

    /// One inspecting window's "this is what I have open" callbacks, made once
    /// each. See [`Self::plugin_select`] for why they are not built per render.
    fn window_toggled(
        &self,
        ctx: &Context<Self>,
        id: WindowId,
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

    fn window_expanded(&self, ctx: &Context<Self>, id: WindowId) -> Callback<Option<GlobalId>> {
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
    fn present_windows(&self) -> Vec<(WindowId, WinUi)> {
        // Nothing is here unconditionally. The mixer used to be, and while it
        // was, closing the last one did nothing whatsoever: the close button
        // took it out of the open set and this put it straight back. A mixer is
        // opened by a press like everything else — from the status bar — and the
        // analyzer is derived from whether anything is being analyzed.
        let present = self
            .rta_open
            .then_some(WindowId::Rta)
            .into_iter()
            .chain(self.open_windows.iter());

        let mut present = present.map(|id| (id, self.ui(id))).collect::<Vec<_>>();
        sort_for_render(&mut present);
        present
    }

    /// Windows currently represented in one dock, optionally omitting the
    /// window being dragged. A minimized floating window lives here until it is
    /// restored to its saved floating geometry.
    fn docked_window_ids(&self, side: DockSide, exclude: Option<WindowId>) -> Vec<WindowId> {
        self.present_windows()
            .into_iter()
            .filter_map(|(id, ui)| {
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
    fn dock_target_at(&self, dragged: WindowId, x: f64, y: f64) -> Option<(DockSide, usize)> {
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
    fn float_size_hint(&self, id: WindowId) -> (f64, f64) {
        let default = id.default_ui();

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
    fn float_geometry(&self, id: WindowId, ui: WinUi) -> WinUi {
        centered(ui, self.float_size_hint(id), viewport_size())
    }

    /// Give a previously untouched docked window an entry of its own before
    /// another interaction (focus or minimize) makes it a persisted one.
    fn remember_docked_geometry(&mut self, id: WindowId) -> bool {
        if self.windows.contains_key(&id) {
            return false;
        }

        self.windows.insert(id, id.default_ui());
        true
    }

    /// Bring every floating window back inside the viewport, reporting whether
    /// anything had to move.
    fn contain_floating(&mut self) -> bool {
        let viewport = viewport_size();
        let mut moved = false;

        for ui in self.windows.values_mut() {
            if !ui.floating {
                continue;
            }

            let contained = contained(ui.clone(), viewport);

            if contained != *ui {
                *ui = contained;
                moved = true;
            }
        }

        moved
    }

    fn apply_layout(&mut self, layout: DecodedLayout) {
        self.windows = layout.windows;
        self.rta_attack = layout.rta_attack;
        self.rta_release = layout.rta_release;
        self.dsp_view = layout.dsp_view;
        self.dock_widths = layout.dock_widths;
        self.settings_tab = layout.settings_tab;
        self.config_target = layout.config_target;
        self.session_target = layout.session_target;
        self.sidechain_target = layout.sidechain_target;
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
        // arriving next is applied rather than skipped as unchanged. Putting the
        // surface back to what it ships as is a session change, and `changed` is
        // where that is seen.
        let Some(payload) = payload else {
            self.layout_payload = None;
            return;
        };

        // Already the surface. A layout written here was applied to the model as
        // it went and never comes back, so reaching this with an unchanged
        // payload means nothing has moved — not that our own write is in flight.
        if self.layout_payload.as_deref() == Some(payload.as_str()) {
            return;
        }

        if let Some(layout) = decode_layout(&payload) {
            self.apply_layout(layout);
        }

        self.layout_payload = Some(payload);
    }

    fn persist_layout(&mut self) {
        let open = self.open_windows.open_windows().clone();
        self.write_layout(&open);
    }

    /// Write the layout with an explicit set of open windows.
    ///
    /// Only the reset needs to say which: closing every window is announced to
    /// the app and comes back a moment later, so reading the set held here would
    /// store the arrangement that is being discarded.
    fn write_layout(&mut self, open: &BTreeSet<WindowId>) {
        let payload = match encode_layout(
            &self.windows,
            open,
            self.rta_attack,
            self.rta_release,
            self.dsp_view,
            self.dock_widths,
            self.settings_tab,
            self.config_target,
            self.session_target,
            self.sidechain_target,
        ) {
            Ok(payload) => payload,
            Err(error) => {
                self.errors.emit(Error::new(Message::SavingLayout, error));
                return;
            }
        };

        self.layout_payload = Some(payload.clone());
        self.global.set_config(LAYOUT_KEY, payload, LAYOUT_SCOPE);
    }

    /// Render one window (docked or floating) with its chrome and body.
    fn render_window(&self, ctx: &Context<Self>, id: WindowId, ui: WinUi) -> Html {
        let link = ctx.link();

        let on_toggle_float = link.callback(move |_| Msg::ToggleFloat(id));
        let on_focus = link.callback(move |_: MouseEvent| Msg::Focus(id));
        let on_minimize = link.callback(move |_| Msg::Minimize(id));
        let on_maximize = link.callback(move |_| Msg::ToggleMaximize(id));
        let on_close = link.callback(move |_| Msg::Close(id));
        let on_drag_start =
            link.callback(move |e: MouseEvent| Msg::DragStart(id, DragFrom::Titlebar, e));

        let body = match id {
            WindowId::Mix(view) => html! {
                <Mix
                    {view}
                    ready={ctx.props().ready}
                    onwebsocketerror={ctx.props().onwebsocketerror.clone()}
                />
            },
            WindowId::Sidechains => html! {
                <SidechainsWindow
                    ready={ctx.props().ready}
                    focus={self.sidechain_target}
                    onselect={link.callback(Msg::SelectSidechain)}
                />
            },
            WindowId::Routing(filter) => html! {
                <Routing
                    ready={ctx.props().ready}
                    filter_from={filter.from}
                    filter_to={filter.to}
                    filter_bus={filter.bus}
                    onwebsocketerror={ctx.props().onwebsocketerror.clone()}
                />
            },
            WindowId::Graph(graph) => html! {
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
            WindowId::Rta => html! {
                <Rta
                    attack={Some(self.rta_attack)}
                    release={Some(self.rta_release)}
                    onattack={self.on_rta_attack.clone()}
                    onrelease={self.on_rta_release.clone()}
                />
            },
            WindowId::Settings => html! {
                <Settings
                    tab={self.settings_tab}
                    meters={ctx.props().meters}
                    graph={ctx.props().graph}
                    solo={ctx.props().solo}
                    ontab={self.on_settings_tab.clone()}
                    onresetlayout={self.on_reset_layout.clone()}
                />
            },
            WindowId::Plugins(host) => {
                // What this window was left showing, whether it was named by a
                // press on a strip or picked inside the panel — both write here,
                // so there is one answer rather than a transient one shadowing a
                // stored one that disagreed with it.
                let focus = ui.selected;
                let section = ui.section;
                let onselect = self.plugin_select(ctx, host);
                let onsection = self.plugin_section(ctx, host);
                html! { <Plugins {host} {focus} {section} {onselect} {onsection} /> }
            }
            // One window aimed at one strip at a time. It can be open with
            // nothing to show — the layout puts it back before anything has
            // been pressed, and whatever it was aimed at may since have been
            // removed — so it says so rather than rendering a form over
            // nothing.
            WindowId::Config => match self.config_aim() {
                Some(target) => {
                    html! { <Config {target} /> }
                }
                None => html! {
                    <p class="config-empty">{self.l10n.text("config-empty")}</p>
                },
            },
            WindowId::Dsp => html! {
                <Dsp view={self.dsp_view} onview={self.on_dsp_view.clone()} />
            },
            WindowId::Rules(rules) => html! { <Rules filter_port={rules.port} /> },
            WindowId::Inspector => {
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
            WindowId::Session => match self.session_aim() {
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

        let close = id.closable().then(|| {
            html! {
                <span class="window-btn" title={self.l10n.text("window-close")} onclick={on_close}>
                    <span class="icon x-mark" />
                </span>
            }
        });

        html! {
            // `data-window` is what the browser tests read to say which windows
            // are up; see `crate::e2e`. The same string the key is derived from,
            // because they answer the same question — which window this is.
            <div
                key={id.key()}
                data-window={id.key()}
                {class}
                style={style}
                ref={self.window_ref(id)}
                onmousedown={on_focus}
            >
                <div class="window-title" onmousedown={on_drag_start}>
                    <span class={classes!("icon", id.icon())} aria-hidden="true" />
                    <span class="window-title-text">{self.window_title(id)}</span>
                    <span
                        class="window-actions"
                        onmousedown={Callback::from(|e: MouseEvent| e.stop_propagation())}
                    >
                        {self.window_tools(ctx, id)}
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
        let target = self.config_target?;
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
        let session_id = self.session_target?;

        self.global
            .sessions()
            .borrow()
            .contains_key(&session_id)
            .then_some(session_id)
    }

    /// What a window is called in its titlebar and on its tab.
    ///
    /// [`WindowId::title`] for everything whose name is a property of the window
    /// itself. The edit window is the exception: what it is called depends on
    /// what it is *aimed at*, which is not part of its identity the way a
    /// routing window's filter is — so the answer lives here, where the aim is,
    /// rather than being reached for from inside the id.
    fn window_title(&self, id: WindowId) -> String {
        // A mixer is titled after the view it is showing, which is what tells
        // two of them apart on a row of tabs. The name is the view's rather than
        // the window's: renaming a tab is a change to the arrangement it holds.
        if let WindowId::Mix(view) = id {
            return self.view.name_of(view, &self.l10n);
        }

        // Named after the session it is showing, the same way the edit window
        // is named after the strip: one window, so the name is what tells you
        // which of them you are looking at.
        if let WindowId::Session = id {
            let Some(name) = self.session_aim().and_then(|id| self.session_name(id)) else {
                return self.l10n.text("window-session");
            };

            return self
                .l10n
                .msg("window-session-target", &args([("name", name.as_str())]));
        }

        let WindowId::Config = id else {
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
                    Msg::Press(WindowId::Inspector, Press::Show)
                })}
            >
                <span class={classes!("icon", WindowId::Inspector.icon())} />
            </span>
        }
    }

    /// The button that widens a filtered window back to all of what it shows.
    fn clear_filter(&self, ctx: &Context<Self>, id: WindowId, whole: WindowId) -> Html {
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

    fn window_tools(&self, ctx: &Context<Self>, id: WindowId) -> Html {
        let link = ctx.link();

        // A links window says what is connected; the rules window says what asked
        // for it. Reached from here because the matrix is where somebody
        // notices that a cell is held by a rule, and because a matrix has no row
        // of its height to spare for a toolbar of its own.
        if let WindowId::Graph(graph) = id {
            let rules = WindowId::Rules(RulesFilter::port(graph.port));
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
        if let WindowId::Rules(_) = id {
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
        if id == WindowId::Config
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
                            Msg::Press(WindowId::Routing(routes), Press::Show)
                        })}
                    >
                        <span class={classes!("icon", WindowId::Routing(routes).icon())} />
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
        let WindowId::Mix(view) = id else {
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
    fn render_minimized(&self, ctx: &Context<Self>, id: WindowId) -> Html {
        let on_restore = ctx.link().callback(move |_| Msg::Restore(id));
        let on_close = ctx.link().callback(move |_| Msg::Close(id));

        let close = id.closable().then(|| {
            html! {
                <span class="window-btn" title={self.l10n.text("window-close")} onclick={on_close}>
                    <span class="icon x-mark" />
                </span>
            }
        });

        html! {
            <div
                key={id.key()}
                data-window={id.key()}
                class="window window-minimized"
                ref={self.window_ref(id)}
            >
                <div class="window-title" onclick={on_restore} title={self.l10n.text("window-expand")}>
                    <span class={classes!("icon", id.icon())} aria-hidden="true" />
                    <span class="window-title-text">{self.window_title(id)}</span>
                    <span
                        class="window-actions"
                        onclick={Callback::from(|e: MouseEvent| e.stop_propagation())}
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
            settings_tab: SettingsTab::default(),
            config_target: None,
            session_target: None,
            sidechain_target: None,
            confirm_remove: false,
            remove_anchor: NodeRef::default(),
            viewport_listener: None,
            windows: HashMap::new(),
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
            dock_widths: [DEFAULT_DOCK_PERCENT; 2],
            layout_payload: None,
            drag: None,
            dock_target: None,
            rta_attack: Attack::default(),
            rta_release: Release::default(),
            dsp_view: DspView::default(),
            rta_open: false,
            rta_was_active: false,
            resize: None,
            dock_resize: None,
            dock_height_resize: None,
        };
        manager.load_layout();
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
                self.open_windows = open_windows;

                // A window replaced in place hands its box to what replaced it,
                // which is the whole of what "in place" means: same dock, same
                // size, same position in it. Done before the placement below, so
                // the new one is already placed and is not given defaults.
                if let Some((from, to)) = self.open_windows.retargeted()
                    && let Some(ui) = self.windows.remove(&from)
                {
                    self.windows.insert(to, ui);
                }

                // A press that named a strip to edit is adopted, so that it is
                // what the layout stores and what the window still shows once
                // the press itself has been superseded. Before the persist
                // below, or the write would carry the previous aim.
                if let Some(target) = self.open_windows.config_of()
                    && self.config_target != Some(target)
                {
                    self.config_target = Some(target);
                }

                if let Some(session_id) = self.open_windows.session_of()
                    && self.session_target != Some(session_id)
                {
                    self.session_target = Some(session_id);
                }

                if should_persist {
                    for id in opened {
                        // Placed only if it has never been placed. A window that
                        // has been moved since keeps where it was left.
                        //
                        // First in its dock rather than last: a window is placed
                        // at the moment it is asked for, and the dock it lands
                        // in already holds whatever was asked for before it, so
                        // appending puts the one thing the hand is reaching for
                        // furthest from the top and, in a dock that is already
                        // full, off the bottom of it.
                        if !self.windows.contains_key(&id) {
                            let side = id.default_dock();
                            let docked = self.docked_window_ids(side, Some(id));
                            dock_window_at(&mut self.windows, side, docked, id, 0);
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
                        let Some(ui) = self.windows.get(&id) else {
                            continue;
                        };

                        if ui.floating || ui.dock == DockSide::Center {
                            continue;
                        }

                        for other in self.docked_window_ids(ui.dock, Some(id)) {
                            entry(&mut self.windows, other).minimized = true;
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
                    if let Some(id) = self.open_windows.asked_for() {
                        let ui = entry(&mut self.windows, id);
                        ui.minimized = false;
                        bring_to_front(&mut self.windows, id);
                    }

                    self.persist_layout();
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
                if self.settings_tab == tab {
                    return false;
                }

                self.settings_tab = tab;
                self.persist_layout();
                true
            }
            Msg::Nothing => false,
            Msg::Press(id, press) => {
                // An effect named by a press is this window's own choice, and is
                // written here exactly as one picked inside it is. It used to
                // live only in the press — cleared by the next press anywhere,
                // stored nowhere — so the panel was showing an effect no part of
                // the arrangement knew about, and the first thing to rebuild the
                // panel had nothing to rebuild it from.
                if let (WindowId::Plugins(host), Press::ShowPlugin(plugin_id)) = (id, press) {
                    let ui = entry(&mut self.windows, WindowId::Plugins(host));

                    if ui.selected != Some(plugin_id) {
                        ui.selected = Some(plugin_id);
                        self.persist_layout();
                    }
                }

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
                if let Some(target) = self.config_target.take() {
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
                    self.open_windows.close(WindowId::Config);
                }

                self.persist_layout();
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
                let ui = entry(&mut self.windows, WindowId::Plugins(host));

                if ui.selected == plugin {
                    return false;
                }

                ui.selected = plugin;
                self.persist_layout();
                true
            }
            // The section beside the slot, written the same way and for the same
            // reason: both say what one plugin window is showing, and a window
            // that came back on a different band of the same equalizer has
            // forgotten as much as one that came back on a different effect.
            Msg::SelectSection(host, section) => {
                let ui = entry(&mut self.windows, WindowId::Plugins(host));

                if ui.section == section {
                    return false;
                }

                ui.section = section;
                self.persist_layout();
                true
            }
            // What an inspecting window has open, written where every other
            // thing a window shows is. `entry` conjures the window's defaults if
            // it has never been placed, which is the ordinary case here: opening
            // a row is often the first thing done to a list just put up.
            Msg::SetToggled(id, toggled) => {
                let ui = entry(&mut self.windows, id);

                if ui.toggled == *toggled {
                    return false;
                }

                ui.toggled = (*toggled).clone();
                self.persist_layout();
                true
            }
            Msg::SetExpanded(id, expanded) => {
                let ui = entry(&mut self.windows, id);

                if ui.expanded == expanded {
                    return false;
                }

                ui.expanded = expanded;
                self.persist_layout();
                true
            }
            // A layout field rather than one on the window, unlike the effect
            // above: there is one keying window, so there is one answer.
            Msg::SelectSidechain(target) => {
                if self.sidechain_target == target {
                    return false;
                }

                self.sidechain_target = target;
                self.persist_layout();
                true
            }
            Msg::ToggleFloat(id) => {
                let ui = self.ui(id);

                if !ui.floating {
                    let ui = self.float_geometry(id, ui);
                    self.windows.insert(id, ui);
                } else {
                    // The dock button has no pointer position to target, so put
                    // the window after the existing expanded windows of the dock
                    // it came out of.
                    let docked = self.docked_window_ids(ui.dock, Some(id));
                    let index = docked.len();
                    dock_window_at(&mut self.windows, ui.dock, docked, id, index);
                }

                bring_to_front(&mut self.windows, id);
                self.persist_layout();
                true
            }
            Msg::Focus(id) => {
                let remembered = self.remember_docked_geometry(id);
                let changed = bring_to_front(&mut self.windows, id) || remembered;
                if changed {
                    self.persist_layout();
                }
                changed
            }
            // Maximizing does not move the window: it is still docked or
            // floating exactly where it was, and is simply being drawn over
            // everything until it is put back.
            Msg::ToggleMaximize(id) => {
                self.remember_docked_geometry(id);
                let mut ui = self.ui(id);
                ui.maximized = !ui.maximized;
                ui.minimized = false;
                self.windows.insert(id, ui);
                bring_to_front(&mut self.windows, id);
                self.persist_layout();
                true
            }
            Msg::Minimize(id) => {
                self.remember_docked_geometry(id);
                let mut ui = self.ui(id);

                // A floating window has no current dock position. Put its
                // minimized title after the existing residents of the dock it
                // belongs to, while retaining its floating geometry for
                // restoration.
                if ui.floating {
                    let docked = self.docked_window_ids(ui.dock, Some(id));
                    let index = docked.len();
                    order_in_dock(&mut self.windows, ui.dock, docked, id, index);
                    ui = self.ui(id);
                }

                ui.minimized = true;
                self.windows.insert(id, ui);
                bring_to_front(&mut self.windows, id);
                self.persist_layout();
                true
            }
            Msg::Restore(id) => {
                let mut ui = self.ui(id);
                ui.minimized = false;
                self.windows.insert(id, ui);
                bring_to_front(&mut self.windows, id);
                self.persist_layout();
                true
            }
            Msg::SetRtaAttack(attack) => {
                if self.rta_attack == attack {
                    return false;
                }

                self.rta_attack = attack;
                self.persist_layout();
                true
            }
            Msg::SetRtaRelease(release) => {
                if self.rta_release == release {
                    return false;
                }

                self.rta_release = release;
                self.persist_layout();
                true
            }
            Msg::SetDspView(view) => {
                if self.dsp_view == view {
                    return false;
                }

                self.dsp_view = view;
                self.persist_layout();
                true
            }
            Msg::DragStart(id, from, e) => {
                self.remember_docked_geometry(id);
                let ui = self.ui(id);

                e.prevent_default();
                self.resize = None;
                self.dock_resize = None;
                self.dock_height_resize = None;
                self.dock_target = None;
                bring_to_front(&mut self.windows, id);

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
                self.windows.insert(drag.id, ui);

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
                    if allow_dock && let Some((side, index)) = dock_target {
                        let docked = self.docked_window_ids(side, Some(drag.id));
                        dock_window_at(&mut self.windows, side, docked, drag.id, index);
                    }

                    self.persist_layout();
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
                self.windows.insert(resize.id, ui);
                true
            }
            Msg::ResizeEnd => {
                let was = self.resize.take();
                if was.is_some() {
                    self.persist_layout();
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
                let layout = DecodedLayout::default();
                let open = layout.open.clone();
                self.apply_layout(layout);
                self.write_layout(&open);
                true
            }
            Msg::DockResizeEnd => {
                let was = self.dock_resize.take();
                if was.is_some() {
                    self.persist_layout();
                }
                was.is_some()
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
                self.windows.insert(resize.id, ui);
                true
            }
            Msg::DockHeightEnd => {
                let was = self.dock_height_resize.take();
                if was.is_some() {
                    self.persist_layout();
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
                        self.close_rta();
                    }
                    // A mixer's arrangement goes with it. It is the window's
                    // own: leaving it behind would mean the next mixer opened
                    // inherited a set of hidden strips nobody chose, and there
                    // would be no way to reach it to clear them.
                    WindowId::Mix(view) => {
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
        let mut docked: [Vec<(WindowId, WinUi)>; 3] = [Vec::new(), Vec::new(), Vec::new()];
        let mut floating = Vec::new();
        let mut maximized = Vec::new();

        for (id, ui) in self.present_windows() {
            // A maximized window is drawn over the whole workspace, so it leaves
            // the dock it is in rather than stretching it. Where it belongs is
            // untouched, which is what putting it back means.
            if ui.maximized && !ui.minimized {
                maximized.push(self.render_window(ctx, id, ui));
                continue;
            }

            if ui.floating && !ui.minimized {
                floating.push(self.render_window(ctx, id, ui));
                continue;
            }

            match ui.dock {
                DockSide::Left => docked[0].push((id, ui)),
                DockSide::Center => docked[1].push((id, ui)),
                DockSide::Right => docked[2].push((id, ui)),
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
                    .then(|| present.iter().max_by_key(|(id, ui)| (ui.z, *id)))
                    .flatten()
                    .map(|(id, _)| *id);

                let tabs = tabbed.then(|| {
                    let mut tabs = Vec::with_capacity(present.len() + 1);

                    for (index, &(id, _)) in present.iter().enumerate() {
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
                            (e.button() == MIDDLE_BUTTON && id.closable()).then(|| {
                                e.prevent_default();
                                Msg::Close(id)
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
                                <span class={classes!("icon", id.icon())} aria-hidden="true" />
                                <span class="tab-text">{self.window_title(id)}</span>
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
                    .map(|(id, ui)| {
                        if ui.minimized {
                            self.render_minimized(ctx, id)
                        } else {
                            self.render_window(ctx, id, ui)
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
        ResizeEdges, RoutingFilter, Section, SettingsTab, WinUi, WindowId, bring_to_front,
        centered, contained, decode_layout, dock_insertion_index, dock_window_at, docked_height,
        encode_layout, order_in_dock, resized, resized_dock, resized_dock_height, sort_for_render,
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

    /// A graph window filtered to one port is a *different window* from the one
    /// showing the whole of that side, so the port it is narrowed to has to
    /// survive the round trip — otherwise a layout holding both restores two
    /// copies of the same one.
    #[test]
    fn layout_roundtrips_which_port_a_graph_window_is_showing() {
        let side = WindowId::Graph(GraphFilter::side(Direction::Input));
        let one = WindowId::Graph(GraphFilter::port(Direction::Input, PortId::new(4)));

        let open = BTreeSet::from([side, one]);

        let payload = encode_layout(
            &HashMap::from([(side, window()), (one, window())]),
            &open,
            Attack::default(),
            Release::default(),
            DspView::default(),
            [super::DEFAULT_DOCK_PERCENT; 2],
            SettingsTab::default(),
            None,
            None,
            None,
        )
        .unwrap();

        assert_eq!(decode_layout(&payload).unwrap().open, open);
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
                // Which effect a panel is editing is part of the arrangement a
                // session puts back, not something it works out again — and so
                // is which of that effect's sections is being worked on, one
                // level finer.
                selected: Some(PluginId::new(21)),
                section: Some(Section::Band(2)),
                ..window()
            },
        );
        let open = BTreeSet::from([plugin]);

        // Frozen on a stretch of the past rather than following the live edge,
        // which is the case worth pinning down: a chart two people are looking
        // into together is no use if one of them reopens it on a different
        // minute.
        let dsp_view = DspView {
            span: 900,
            end: Some(4_321),
        };

        let payload = encode_layout(
            &windows,
            &open,
            Attack::Slow,
            Release::Fast,
            dsp_view,
            [32.0, 18.0],
            SettingsTab::Graph,
            None,
            None,
            None,
        )
        .unwrap();
        let decoded = decode_layout(&payload).unwrap();

        assert_eq!(decoded.windows, windows);
        assert_eq!(decoded.open, open);
        assert_eq!(decoded.rta_attack, Attack::Slow);
        assert_eq!(decoded.rta_release, Release::Fast);
        assert_eq!(decoded.dsp_view, dsp_view);
        assert_eq!(decoded.dock_widths, [32.0, 18.0]);
        assert_eq!(decoded.settings_tab, SettingsTab::Graph);
    }

    /// What an inspecting window has open belongs to that window, so it comes
    /// back with it — and, the layout being the session's, reaches whichever
    /// other screen is looking through the same one.
    ///
    /// These name PipeWire globals rather than anything livemix hands out, so
    /// they are written as the plain numbers they print as everywhere else.
    #[test]
    fn layout_roundtrips_what_an_inspecting_window_has_open() {
        let inspector = WindowId::Inspector;
        let graph = WindowId::Graph(GraphFilter::side(Direction::Input));

        let windows = HashMap::from([
            (
                inspector,
                WinUi {
                    toggled: BTreeSet::from([GlobalId::new(42), GlobalId::new(7)]),
                    ..window()
                },
            ),
            (
                graph,
                WinUi {
                    expanded: Some(GlobalId::new(91)),
                    ..window()
                },
            ),
        ]);

        let payload = encode_layout(
            &windows,
            &BTreeSet::from([inspector, graph]),
            Attack::default(),
            Release::default(),
            DspView::default(),
            [super::DEFAULT_DOCK_PERCENT; 2],
            SettingsTab::default(),
            None,
            None,
            None,
        )
        .unwrap();

        assert!(
            payload.contains("\"toggled\":[7,42]"),
            "a global is written as anything but the number it prints as: {payload}"
        );

        assert_eq!(decode_layout(&payload).unwrap().windows, windows);
    }

    /// There is one edit window, so what it is aimed at is the layout's to
    /// remember — a session that put it up on a strip should find it there.
    #[test]
    fn layout_roundtrips_what_the_edit_window_is_aimed_at() {
        let target = ConfigTarget::BusInput(BusId::new(3), PortId::new(9));

        let payload = encode_layout(
            &HashMap::new(),
            &BTreeSet::from([WindowId::Config]),
            Attack::default(),
            Release::default(),
            DspView::default(),
            [super::DEFAULT_DOCK_PERCENT; 2],
            SettingsTab::default(),
            Some(target),
            None,
            None,
        )
        .unwrap();

        let decoded = decode_layout(&payload).unwrap();

        assert_eq!(decoded.config_target, Some(target));
        assert!(decoded.open.contains(&WindowId::Config));
    }

    /// The same holds for the session window, which is aimed the same way and
    /// for the same reason.
    #[test]
    fn layout_roundtrips_what_the_session_window_is_naming() {
        let session_id = SessionId::new(7);

        let payload = encode_layout(
            &HashMap::new(),
            &BTreeSet::from([WindowId::Session]),
            Attack::default(),
            Release::default(),
            DspView::default(),
            [super::DEFAULT_DOCK_PERCENT; 2],
            SettingsTab::default(),
            None,
            Some(session_id),
            None,
        )
        .unwrap();

        let decoded = decode_layout(&payload).unwrap();

        assert_eq!(decoded.session_target, Some(session_id));
        assert!(decoded.open.contains(&WindowId::Session));
    }

    /// And for the keying window, which is the third of the singletons and is
    /// aimed from inside itself rather than by a press elsewhere. Which link its
    /// settings are showing is a thing to come back to — a detector is set up
    /// against the strip keying it, which is not one sitting.
    #[test]
    fn layout_roundtrips_which_sidechain_link_is_being_looked_at() {
        for host in [
            ChainHost::Port { id: PortId::new(4) },
            ChainHost::Bus { id: BusId::new(9) },
        ] {
            let target = (host, PluginId::new(21));

            let payload = encode_layout(
                &HashMap::new(),
                &BTreeSet::from([WindowId::Sidechains]),
                Attack::default(),
                Release::default(),
                DspView::default(),
                [super::DEFAULT_DOCK_PERCENT; 2],
                SettingsTab::default(),
                None,
                None,
                Some(target),
            )
            .unwrap();

            let decoded = decode_layout(&payload).unwrap();

            assert_eq!(decoded.sidechain_target, Some(target));
            assert!(decoded.open.contains(&WindowId::Sidechains));
        }
    }

    /// Which dock a window is in, an explicit docked height, and a size that was
    /// chosen by hand are all things the surface would be putting back wrongly
    /// rather than merely incompletely if they did not survive a round trip.
    #[test]
    fn layout_roundtrips_dock_side_docked_height_and_a_hand_set_size() {
        let windows = HashMap::from([(
            WindowId::Mix(FIRST_VIEW),
            WinUi {
                floating: false,
                dock: DockSide::Left,
                dock_height: Some(420.0),
                sized: true,
                ..window()
            },
        )]);

        let payload = encode_layout(
            &windows,
            &BTreeSet::new(),
            Attack::default(),
            Release::default(),
            DspView::default(),
            [super::DEFAULT_DOCK_PERCENT; 2],
            SettingsTab::default(),
            None,
            None,
            None,
        )
        .unwrap();

        assert_eq!(decode_layout(&payload).unwrap().windows, windows);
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
            DspView::default(),
            [super::DEFAULT_DOCK_PERCENT; 2],
            SettingsTab::default(),
            None,
            None,
            None,
        )
        .unwrap();
        let decoded = decode_layout(&payload).unwrap();

        assert_eq!(
            decoded.windows[&WindowId::Plugins(host)],
            WindowId::Plugins(host).default_ui()
        );
        assert_eq!(
            decoded.windows[&WindowId::Settings],
            WindowId::Settings.default_ui()
        );
        assert_eq!(decoded.open, open);
    }

    /// A mixer is an ordinary window now: it can be closed, so which ones are
    /// up is exactly what the layout has to remember. Only the analyzer is
    /// derived, following whether anything is being analyzed.
    #[test]
    fn a_mixer_is_recorded_as_open_and_the_analyzer_is_not() {
        let open = BTreeSet::from([WindowId::Mix(FIRST_VIEW), WindowId::Rta]);

        let payload = encode_layout(
            &HashMap::from([
                (WindowId::Mix(FIRST_VIEW), window()),
                (WindowId::Rta, window()),
            ]),
            &open,
            Attack::default(),
            Release::default(),
            DspView::default(),
            [super::DEFAULT_DOCK_PERCENT; 2],
            SettingsTab::default(),
            None,
            None,
            None,
        )
        .unwrap();

        assert_eq!(
            decode_layout(&payload).unwrap().open,
            BTreeSet::from([WindowId::Mix(FIRST_VIEW)])
        );
    }

    /// Which part of the graph a routing window shows is its identity, so it has
    /// to survive a round trip whole — a filter read back wrong is a window
    /// showing somebody else's routes.
    #[test]
    fn a_routing_window_is_stored_by_what_it_is_filtered_to() {
        let filters = [
            RoutingFilter::default(),
            RoutingFilter::port(Direction::Input, PortId::new(3)),
            RoutingFilter::port(Direction::Output, PortId::new(4)),
            RoutingFilter::bus(BusId::new(9)),
        ];

        let open = filters.map(WindowId::Routing).into_iter().collect();

        let payload = encode_layout(
            &HashMap::new(),
            &open,
            Attack::default(),
            Release::default(),
            DspView::default(),
            [super::DEFAULT_DOCK_PERCENT; 2],
            SettingsTab::default(),
            None,
            None,
            None,
        )
        .unwrap();

        assert_eq!(decode_layout(&payload).unwrap().open, open);
    }

    /// Nothing opens floating. A window floats by being dragged out, so where
    /// one opens is always somewhere it can be put back to.
    #[test]
    fn every_window_opens_docked() {
        for id in [
            WindowId::Mix(FIRST_VIEW),
            WindowId::Rta,
            WindowId::Settings,
            WindowId::Routing(RoutingFilter::default()),
            WindowId::Graph(GraphFilter::side(Direction::Input)),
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
            WindowId::Mix(FIRST_VIEW),
            WindowId::Routing(RoutingFilter::default()),
            WindowId::Graph(GraphFilter::side(Direction::Input)),
            WindowId::Graph(GraphFilter::side(Direction::Output)),
        ] {
            assert_eq!(id.default_ui().dock, DockSide::Center);
        }

        assert_eq!(WindowId::Mix(FIRST_VIEW).default_ui().dock_height, None);

        for id in [WindowId::Rta, WindowId::Settings] {
            assert_eq!(id.default_ui().dock, DockSide::Right);
            assert!(
                id.default_ui().dock_height.is_some(),
                "a panel opens at the height it asks for, not at a share of \
                 whatever its neighbours happen to be using"
            );
        }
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
            DspView::default(),
            [super::DEFAULT_DOCK_PERCENT; 2],
            SettingsTab::default(),
            None,
            None,
            None,
        )
        .unwrap();

        assert!(decode_layout(&payload).unwrap().open.is_empty());
    }

    /// A dock that has never been dragged is a fixed share of the screen rather
    /// than one sized by what it holds, so opening a second panel into it never
    /// moves the surface beside it.
    #[test]
    fn layouts_without_the_extras_use_the_defaults_for_everything_they_omit() {
        let decoded = decode_layout(r#"{"version":5,"windows":[]}"#).unwrap();

        assert_eq!(decoded.rta_attack, Attack::Fast);
        assert_eq!(decoded.rta_release, Release::Slow);
        assert_eq!(decoded.dock_widths, [super::DEFAULT_DOCK_PERCENT; 2]);
        assert_eq!(decoded.settings_tab, SettingsTab::Meters);

        // A *stored* layout with no windows in it is a workspace somebody
        // emptied, which is not the same as never having arranged one. The
        // default is what the latter gets, and it holds a mixer.
        assert!(decoded.open.is_empty());
        assert_eq!(
            DecodedLayout::default().open,
            BTreeSet::from([WindowId::Mix(FIRST_VIEW)])
        );
    }

    /// A dock width stored in pixels would read as a percentage, and a `600`
    /// read that way is the whole screen; a layout from before the centre dock
    /// existed puts the mixer in a twenty-percent side dock. Neither is a
    /// slightly different arrangement of the same thing, so neither is read.
    #[test]
    fn a_layout_this_build_would_read_wrongly_is_not_read_at_all() {
        assert!(decode_layout(r#"{"version":1,"windows":[],"dock_width":600.0}"#).is_none());
        assert!(decode_layout(r#"{"version":2,"windows":[]}"#).is_none());
        // Version 3 never recorded a mixer as open, so read as a version 4 it
        // is a workspace with no surface in it at all.
        assert!(decode_layout(r#"{"version":3,"windows":[]}"#).is_none());
        // Version 4 spelled every key in snake_case, so read as a version 5
        // every one of them is missing and falls back to its default.
        assert!(decode_layout(r#"{"version":4,"windows":[],"rta_release":"fast"}"#).is_none());
    }

    /// Every key in the payload is kebab-case, which is the one thing about it
    /// that cannot be seen from the types: `serde` is spelling these, and a
    /// field added without the rename on the container would go out in Rust's
    /// spelling and be read back by nothing.
    #[test]
    fn a_stored_layout_spells_its_keys_in_kebab_case() {
        let payload = encode_layout(
            &HashMap::from([(WindowId::Settings, WindowId::Settings.default_ui())]),
            &BTreeSet::from([WindowId::Settings]),
            Attack::Medium,
            Release::Medium,
            DspView::default(),
            [30.0, 40.0],
            SettingsTab::Graph,
            None,
            None,
            None,
        )
        .unwrap();

        for key in [
            "rta-attack",
            "rta-release",
            "dsp-view",
            "left-dock-percent",
            "right-dock-percent",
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
            (minimized, floating.clone()),
        ]);

        order_in_dock(&mut windows, DockSide::Right, vec![first], minimized, 1);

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

        dock_window_at(
            &mut windows,
            DockSide::Right,
            vec![first, last],
            inserted,
            1,
        );

        assert_eq!(windows[&first].dock_order, 0);
        assert_eq!(windows[&inserted].dock_order, 1);
        assert_eq!(windows[&last].dock_order, 2);
        assert!(!windows[&inserted].floating);
    }

    /// Dropping into the other dock is a move, not a copy: the window is what
    /// carries which dock it is in, so the drop has to write it.
    #[test]
    fn dropping_into_a_dock_moves_the_window_to_that_side() {
        let mut windows = HashMap::from([(WindowId::Rta, window())]);

        dock_window_at(&mut windows, DockSide::Left, Vec::new(), WindowId::Rta, 0);

        assert_eq!(windows[&WindowId::Rta].dock, DockSide::Left);
        assert!(!windows[&WindowId::Rta].floating);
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
