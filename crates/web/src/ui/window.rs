//! A small window manager for the app's workspace, modelled on the X32's
//! on-screen display area.
//!
//! This is the whole of the surface below the toolbar. There is no router
//! and no page beneath it: everything livemix shows is a window here, which is
//! why what an address used to name a window's own identity names instead:
//! [`WindowKind::Routing`] carries its filter, so two of them can be open on
//! different parts of the graph at once, and both are remembered.
//!
//! [`WindowManager`] hosts a set of panels that live *docked* in one of three
//! docks or are *popped out* into a floating, draggable window (and popped back
//! in). Which panels exist is derived from application state (the RTA is up
//! whenever any channel has analysis enabled, and the rest are opened by a
//! press), while geometry, placement and stacking order are persisted as the
//! session's layout.
//!
//! **What a dock holds is boxes, and what a box holds is windows taking turns.**
//! Dropping a window on another's titlebar puts the two in one box with a row of
//! tabs; every box answers that, floating ones included, and the centre, which
//! has always worked this way, is simply the dock a box usually fills on its
//! own. There is nothing to *minimize* any more: a window opens as a tab of
//! whatever is already at the top of its dock — any of the three, the centre
//! included — so it has the whole of its box rather than a share of a column,
//! and what was there is one press away. That happens on **every** open until
//! somebody moves the window themselves, after which it is left exactly where
//! they put it; see [`WinUi::arranged`].
//!
//! The two side docks are given a share of the viewport each, independently, and
//! the centre takes whatever they leave over. Down a side, the boxes divide its
//! height equally until a divider between two of them is dragged. Storing every
//! one of those as a percentage rather than as pixels is what keeps them
//! shares: the browser holds the invariant through a window resize without
//! anything here being told about it.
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

use api::{
    BusId, ChainHost, Direction, GlobalId, GraphLinkId, PluginId, PortId, SampleTarget, SessionId,
    ValueExt,
};
use musli::{Decode, Encode};
use musli_web::web03::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{HtmlElement, MouseEvent};
use yew::prelude::*;

use crate::components::{
    AnalyzerConfig, Attack, Config, ConfigTarget, Confirm, Dsp, DspView, FIRST_VIEW, Feeding, Flow,
    Controllers, GraphLinks, Inspector, Logs, MeterConfig, MidiMappings, MidiMonitor, Mix,
    MixView, MixViewId,
    Plugins, PluginsMode, Raw, Release, Routing, Rta, RtaView, Rules, Section, SessionConfig,
    Settings, SettingsTab, StripKey, Surface, SurfaceId, SurfaceView, Tracks,
};
use crate::error::{Error, ErrorSink, Message};
use crate::l10n::{L10n, args};
use crate::state::{Change, Global, Listener};
use crate::stored::is_default;
use crate::theme::ThemeConfig;
use crate::ui::ContextMenu;

/// Identifies a managed window. Add a variant here (plus its presence rule and
/// content in [`WindowManager::view`]) to host another panel.
///
/// The order of the variants is the order windows break ties in, both for
/// stacking and for their position in a dock, so the mixer leads.
///
/// Everything livemix shows is one of these. There is no router and no page
/// beneath them: what a route used to name, a window's own identity names,
/// which is why the routing matrix carries its filter here rather than in a
/// path.
///
/// A filter being part of the identity does *not* mean a window per filter.
/// There is one routing window, one rules window and one links window per side
/// of the graph, and a press naming a narrower part of what one of them is about
/// navigates it in place; see [`WindowKind::same_window`], which is where that
/// is decided, and [`Press::Retarget`], which is how it is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum WindowKind {
    /// One mixing surface. There may be several, each a saved arrangement of
    /// the same mixer, so which one is part of the window's identity.
    Mix(MixViewId),
    /// One control surface: a grid of live references to controls that live
    /// elsewhere. There may be several, so which one is part of the identity —
    /// exactly as a mixer's view is, and placed beside it here because the
    /// variant order is what breaks ties in the dock and the stack, and a
    /// surface is a working surface like a mixer.
    Surface(SurfaceId),
    /// Every recording track, as lanes of takes on one ruler.
    ///
    /// One of it, and unaimed. A lane is not a thing you look at one of: the
    /// whole point of a shared transport is that two takes recorded together
    /// line up, and they can only be seen to if they are drawn against the same
    /// ruler. Beside the working surfaces because it is one — it is read across,
    /// and it is mixed against.
    Tracks,
    /// The realtime analyzer.
    Rta,
    /// The plugin chains of one host: the rail of slots, the gaps between them,
    /// and the button that adds one. What a slot *does* is not here; see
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
    /// window: two effects side by side is a thing to want (an equalizer above
    /// the compressor it feeds, or the same equalizer on two strips), and it is
    /// the window's identity that decides whether that is possible.
    Plugin(ChainHost, PluginId),
    /// The routing matrix, showing the part of the graph its filter names.
    Routing(RoutingFilter),
    /// Every sidechain link there is: which strip keys which detector.
    ///
    /// Filterless, unlike the routing matrix, because a plugin has exactly one
    /// detector: the grid is one-hot down each column and is already as small
    /// as the links make it.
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
    /// Filtered like the links window rather than aimed like the edit window,
    /// and one window like it too: a press on a cell held by a rule opens *that
    /// rule* here, and doing so beside a rules window already up would leave the
    /// answer on a second panel while the one being read went on showing
    /// everything.
    Rules(RulesFilter),
    /// What one strip *is*: its name, its layout, its colours, where it meters.
    ///
    /// One window whatever it is pointed at, like the analyzer and unlike the
    /// plugin chains: the strip it is editing is a thing it is shown, not a
    /// thing it is. Two of them would be two answers to "what is being edited",
    /// and the press that opens it always names one.
    Config,
    /// What one keyed table's row actually holds: the key each setting is keyed
    /// by, and the payload kept against it.
    ///
    /// Filtered like the links and rules windows rather than aimed like the edit
    /// window, and one window like them: what it is showing is part of its
    /// identity, and a press naming another row navigates it in place. It was
    /// the settings window's last page, which could only ever be the two
    /// application-level scopes — a page cannot be aimed at a strip, and a strip
    /// is the row whose stored form is most often worth a look.
    Raw(api::RawTarget),
    /// What the DSP is spending of each cycle, and what it has already dropped.
    ///
    /// A dialog until it was one of the last two, which was the wrong shape for
    /// it twice over: a reading that moves every second is something to leave up
    /// beside the mixer while changing what is on it, and a dialog is the one
    /// thing that cannot be. Watching the load while adding the plugin that
    /// causes it meant closing the load to reach the plugin.
    Dsp,
    /// What the server has been saying about itself: the tail of the run's log.
    ///
    /// One of it, and unaimed. There is one log, and the filter over it is a
    /// mode rather than a subject — which is what tells this from the windows
    /// that carry what they are showing in their identity.
    Logs,
    /// Every MIDI mapping there is: the control it drives, the device it
    /// listens to, the message it answers, and the press that clears it.
    ///
    /// One of it, and unaimed, in the family the inspector and the logs are in:
    /// it is a list to look things up in. **It is also the only place a mapping
    /// made by learning can be understood** — learning says "this knob, that
    /// control" and never says which controller number it picked, which is fine
    /// until two knobs send the same one.
    Midi,
    /// What the surfaces are actually *sending*: every message, grouped by the
    /// device it came from, and where each of their controls is now.
    ///
    /// One of it and unaimed, in the same family — but the other half of a pair
    /// with [`WindowKind::Midi`] rather than another list to look things up in.
    /// That one says what livemix is listening for; this says what arrived, and
    /// a knob that does nothing is a question only the two together can answer.
    MidiMonitor,
    /// Every control surface this desk answers to: what each is called, what
    /// colour it is, which ports it is heard on and told on, and what protocol
    /// each of those connections speaks.
    ///
    /// One of it and unaimed, in the family the mappings and the traffic window
    /// are in — it is a list of what there is. **The third of a set**, and the
    /// three answer different halves of one question: this says what the
    /// surfaces *are*, `Midi` says what livemix listens for on them, and
    /// `MidiMonitor` says what actually arrived.
    Controllers,
    /// What one session *is*: its name, the colours the picker draws it in, who
    /// is in it, and the button that unmakes it.
    ///
    /// Aimed rather than identified, exactly like [`WindowKind::Config`] and for
    /// the same reason: the session it is showing is something it is handed by
    /// a press, and two of them would be two answers to which session is being
    /// named.
    Session,
}

/// Which part of the graph the routing window is showing.
///
/// This is what the window is showing rather than a setting inside it, which is
/// why it is part of the identity: opening the routes for a port twice lands on
/// the window already showing them. There is one routing window all the same, so
/// opening them for a *different* port is that window being navigated; see
/// [`WindowKind::same_window`]. Nothing is filtered by default, which is the
/// whole matrix.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct RoutingFilter {
    /// Only the routes leaving this port, or [`PortId::EMPTY`] for all of them.
    pub(crate) from: PortId,
    /// Only the routes arriving at this port, or [`PortId::EMPTY`] for all.
    pub(crate) to: PortId,
    /// Only the routes through this bus.
    pub(crate) bus: Option<BusId>,
    /// Only the routes of this effect: what is keyed into its detector, and
    /// where its outputs are delivered.
    pub(crate) effect: Option<(ChainHost, PluginId)>,
}

/// Which side of the routing matrix a filter is about: what runs down the left,
/// or what runs across the top.
///
/// **The two are independent**, which is the whole point of them being two. A
/// bus is on both axes, so it can be a source without being a destination, and a
/// single answer could not say that at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RoutingAxis {
    From,
    To,
}

impl RoutingAxis {
    /// Both of them, in the order the bar names them, which is the order a route
    /// runs in.
    pub(crate) const ALL: [Self; 2] = [Self::From, Self::To];

    /// What the run of toggles for this side is headed by. The same two words
    /// the matrix's own corner is labelled with, since they name the same two
    /// axes.
    pub(crate) fn key(self) -> &'static str {
        match self {
            RoutingAxis::From => "matrix-from",
            RoutingAxis::To => "matrix-to",
        }
    }

    /// Which side of the desk this axis is.
    ///
    /// **livemix's inputs are sources and its outputs are destinations**, which
    /// is the whole of the mapping and the reason one `RoutingKind` covers both
    /// sides. Anything added to a side is added to that direction.
    pub(crate) fn direction(self) -> api::Direction {
        match self {
            RoutingAxis::From => api::Direction::Input,
            RoutingAxis::To => api::Direction::Output,
        }
    }
}

/// One of the things a route has an end on, which is what the filter bar over a
/// routing window names.
///
/// Beside [`RoutingKinds`] rather than in the component that draws the bar,
/// because the *set* is stored here: a window remembers how much of the graph it
/// is drawing, so what one of them is called is this module's word.
///
/// **A port and not an input or an output.** Which of the two a port is is the
/// axis's answer, not the port's — livemix's inputs are sources and its outputs
/// are destinations — so one kind covers both sides and only the *word* differs.
///
/// **And no effects.** An effect is not a kind of thing on an axis any more, it
/// is a detail of the channel it runs on: it is drawn inside that channel's
/// group and revealed by a press on that channel. A master switch over a
/// per-channel press is two switches in series, which is how "the button does
/// nothing" happens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RoutingKind {
    Ports,
    Buses,
    /// A control port on the way in, a feedback port on the way out.
    ///
    /// **Its own kind rather than a MIDI port among the channels**, because it
    /// is not one: nothing it carries is mixed, every crosspoint on its row is
    /// voided, and a desk with a surface on it would otherwise have a row in
    /// the matrix that can never be ticked sitting among the rows that can. So
    /// it is narrowed to, and away from, on its own.
    Control,
}

impl RoutingKind {
    /// All of them, in the order the bar names them, which is the order a route
    /// runs in: out of an input, through a bus, into an output — and then the
    /// one that is no part of that run at all.
    pub(crate) const ALL: [Self; 3] = [Self::Ports, Self::Buses, Self::Control];

    /// What this is called on the bar, which depends on the side: a port on the
    /// way in is an input and on the way out an output, where a bus is the same
    /// word either way.
    ///
    /// **The control kind wears two different words for the same reason a port
    /// does, and a stronger one**: an input is where a surface is *heard* and an
    /// output is where one is *told*, which are two halves of a conversation
    /// rather than one thing seen from two sides.
    pub(crate) fn key(self, axis: RoutingAxis) -> &'static str {
        match (axis, self) {
            (RoutingAxis::From, RoutingKind::Ports) => "routing-show-inputs",
            (RoutingAxis::To, RoutingKind::Ports) => "routing-show-outputs",
            (_, RoutingKind::Buses) => "routing-show-buses",
            (RoutingAxis::From, RoutingKind::Control) => "routing-show-control",
            (RoutingAxis::To, RoutingKind::Control) => "routing-show-feedback",
        }
    }

    /// What a browser test finds it by. Named after the side and the kind rather
    /// than after the word on it, since a bus wears the same word on both sides.
    pub(crate) fn test(self, axis: RoutingAxis) -> &'static str {
        match (axis, self) {
            (RoutingAxis::From, RoutingKind::Ports) => "routing-from-ports",
            (RoutingAxis::From, RoutingKind::Buses) => "routing-from-buses",
            (RoutingAxis::From, RoutingKind::Control) => "routing-from-control",
            (RoutingAxis::To, RoutingKind::Ports) => "routing-to-ports",
            (RoutingAxis::To, RoutingKind::Buses) => "routing-to-buses",
            (RoutingAxis::To, RoutingKind::Control) => "routing-to-control",
        }
    }
}

/// What one side of a routing window is drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) struct RoutingSide {
    /// Each of them defaults to *shown* rather than to `bool`'s own false: the
    /// set is written whole or not at all, so a field is only ever missing from
    /// a payload written before that kind existed — and what such a payload
    /// meant is a window drawing everything there was.
    #[musli(default = shown)]
    pub(crate) ports: bool,
    #[musli(default = shown)]
    pub(crate) buses: bool,
    #[musli(default = shown)]
    pub(crate) control: bool,
}

/// See [`RoutingSide`]: what a kind nobody has stored an answer for is.
fn shown() -> bool {
    true
}

impl RoutingSide {
    fn of(&mut self, kind: RoutingKind) -> &mut bool {
        match kind {
            RoutingKind::Ports => &mut self.ports,
            RoutingKind::Buses => &mut self.buses,
            RoutingKind::Control => &mut self.control,
        }
    }
}

impl Default for RoutingSide {
    fn default() -> Self {
        Self {
            ports: true,
            buses: true,
            control: true,
        }
    }
}

/// Which kinds of thing a routing window is showing the routes of, a side at a
/// time.
///
/// **Not part of the window's identity**, unlike the filter beside it. What a
/// window is *aimed at* is what tells one routing window from another; this is
/// how much of that aim is on screen, which is the same sort of answer as which
/// groups a mixer is showing. So two routing windows can be looking at the same
/// graph through different kinds, and narrowing one of them to a port does not
/// open a third.
///
/// All of them until somebody says otherwise: a matrix that came up hiding
/// something would be one whose first question is what it is not showing.
///
/// It was one flat set of four answering for *both* ends of every matrix in a
/// stack of them, which is what made the bar unusable: with exactly two kinds
/// showing, neither could be turned off, so every button was either on and
/// disabled or off. A window stored before the split reads both sides as
/// missing and comes up drawing everything, which is what a set nobody has an
/// answer for means here.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) struct RoutingKinds {
    #[musli(default)]
    pub(crate) from: RoutingSide,
    #[musli(default)]
    pub(crate) to: RoutingSide,
}

impl RoutingKinds {
    /// One side of it.
    pub(crate) fn side(self, axis: RoutingAxis) -> RoutingSide {
        match axis {
            RoutingAxis::From => self.from,
            RoutingAxis::To => self.to,
        }
    }

    /// The same set with one kind on one side turned the other way.
    pub(crate) fn toggled(mut self, axis: RoutingAxis, kind: RoutingKind) -> Self {
        let side = match axis {
            RoutingAxis::From => &mut self.from,
            RoutingAxis::To => &mut self.to,
        };

        let shown = side.of(kind);
        *shown = !*shown;
        self
    }

    /// Whether this kind is being drawn on this side.
    pub(crate) fn shows(self, axis: RoutingAxis, kind: RoutingKind) -> bool {
        let mut side = self.side(axis);
        *side.of(kind)
    }
}

/// Part of one channel's group in a routing window that can be opened out.
///
/// Beside [`RoutingKinds`] rather than in the component that draws the presses,
/// for the reason [`RoutingKind`] is here: the *set* is stored here, on the
/// window's own row, so what one of them is called is this module's word.
///
/// **Named by the channel, not by the axis or the line.** A bus opened as a
/// destination is opened as a source too, and a channel's effects come out on
/// both sides at once, because what somebody opened is a *thing* they are asking
/// about rather than a row they are looking at. An effect has no answer of its
/// own: it is the host strip's width in the host strip's colours, so opening a
/// strip's channels opens its effects' with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) enum Opened {
    /// The channels of a strip, and of every effect on it.
    Channels { host: ChainHost },
    /// The effects running on a strip.
    Effects { host: ChainHost },
    /// The ports one node out in the graph publishes, which is a run of rows in
    /// a links window and one row until somebody opens it.
    ///
    /// A PipeWire global rather than anything livemix owns, which is the trade
    /// [`WinUi::toggled`] already makes and for the same reasons: a global id
    /// belongs to one *run* of the daemon, so what a restart puts back may be a
    /// node opened against whatever inherited the number. What that costs is one
    /// run of rows opened that nobody opened, against a window that follows the
    /// screen beside it while the daemon is up.
    Node { id: GlobalId },
}

impl Opened {
    /// The glyph the press wears and the sentence on it.
    ///
    /// The channels press swaps its glyph because opening and closing are two
    /// gestures with two pictures; the effects press keeps one and is *lit*,
    /// because what it says is whether a part of the strip is on show, which is
    /// the shape every other eye-toggle in the application has.
    pub(crate) fn look(self, open: bool) -> (&'static str, &'static str) {
        match (self, open) {
            // A node's ports are its channels as far as this press is concerned:
            // the same glyphs and the same two sentences, because what is being
            // asked is the same question about the thing on the axis.
            (Opened::Channels { .. } | Opened::Node { .. }, false) => {
                ("arrows-pointing-out", "routing-open")
            }
            (Opened::Channels { .. } | Opened::Node { .. }, true) => {
                ("arrows-pointing-in", "routing-close")
            }
            (Opened::Effects { .. }, false) => ("puzzle-piece", "routing-show-fx"),
            (Opened::Effects { .. }, true) => ("puzzle-piece", "routing-hide-fx"),
        }
    }

    /// What a browser test finds the press by.
    ///
    /// One id for both openings, since it is one control: which axis a press
    /// stands on is said by where it is (`data-axis`), exactly as the routing
    /// matrix says it.
    pub(crate) fn test(self) -> &'static str {
        match self {
            Opened::Channels { .. } | Opened::Node { .. } => "routing-open",
            Opened::Effects { .. } => "routing-fx",
        }
    }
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

    /// Both sides of one effect: what feeds its detector and where its outputs
    /// go. The window an effect's own chrome opens, and the one the sidechain
    /// grids used to be.
    pub(crate) fn effect(host: ChainHost, plugin: PluginId) -> Self {
        Self {
            effect: Some((host, plugin)),
            ..Self::default()
        }
    }
}

/// Which part of one side of the graph a links window is showing.
///
/// The window's identity for the same reason a [`RoutingFilter`] is, and
/// navigated in place for the same reason too: there is one links window per
/// side, so asking for one port of a side is that side's window narrowing to it.
///
/// The side is what there is one window *each* of, because the two sides are
/// genuinely two matrices: livemix's inputs are wired from the graph and its
/// outputs to it, so they open in the docks on either side of the surface and
/// the patchbay reads across the workspace the way the signal travels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct GraphFilter {
    /// Which side of livemix is being wired.
    pub(crate) direction: Direction,
    /// Only the links of this port, or [`PortId::EMPTY`] for the whole side.
    pub(crate) port: PortId,
}

impl GraphFilter {
    /// The whole of one side, which is what the toolbar opens.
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
/// What the window is showing rather than a setting inside it, exactly like a
/// [`GraphFilter`]; there is one rules window, so a press naming a narrower part
/// of the same thing navigates it (see [`WindowKind::same_window`]).
///
/// Three answers and not a field per question, because the three are never
/// asked together: a rule is attached to one channel of one port, so naming the
/// rule names the port with it, and a port is on exactly one side of livemix, so
/// naming the port names the side.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum RulesFilter {
    /// Every rule there is.
    #[default]
    All,
    /// Every rule on one livemix port.
    Port(PortId),
    /// One rule, which is what a cell held by one asks to see: the press names
    /// the link that made the connection, so it is that rule the window is
    /// opened on and not the port's whole list, where it would have to be found
    /// again by reading.
    Link(GraphLinkId),
    /// Every MIDI device's rule.
    ///
    /// # Why this is a variant and not a `Port(PortId)` on a reserved id
    ///
    /// **Because nothing requires one.** The obvious reading of "control devices
    /// are mapped to a special port" is a synthetic [`PortId`], and the one
    /// argument for it was that the section header is a `Channel` and a
    /// `Channel` names a port. It does not have to: `ChannelProps::source` is
    /// defaulted, `SampleSource::None` is that default, and it is read in
    /// exactly one place — the meter. A band with no source draws identically
    /// and omits its bar, **which is the correct rendering rather than a
    /// workaround**: a MIDI device rule has no audio passing through it, so it
    /// should have no level.
    ///
    /// With that gone, a reserved id buys nothing and costs two things. It would
    /// have to be argued safe against colliding with a real port, which is a
    /// footnote somebody eventually stops reading; and it would be one careless
    /// step from a `Port` row in the model to make it "work", which would put a
    /// port on the desk that nothing owns — visible to the patchbay and the
    /// routing matrix, and looking correct in the one window it was added for.
    /// A variant cannot be mistaken for [`PortId::EMPTY`] because there is
    /// nothing to mistake.
    ///
    /// The user asked for a special port and gets one in the sense they meant:
    /// the devices as their own section of this window, drawn the same way.
    /// What is declined is a special port in the *model*.
    Control,
}

impl RulesFilter {
    /// The rules on one port, or every rule there is where the port names none.
    ///
    /// `PortId::EMPTY` is how "the whole side" is spelled wherever a filter is
    /// built out of something already filtered, and a `Port(EMPTY)` would be a
    /// second way of saying [`RulesFilter::All`]: one that is not equal to it,
    /// so the window would be filtered to nothing in particular and offer to
    /// clear it.
    pub(crate) fn port(port: PortId) -> Self {
        if port.is_empty() {
            Self::All
        } else {
            Self::Port(port)
        }
    }
}

/// What one keyed row is called, for the raw window's title.
///
/// `None` for the machine's own settings, which is the one row that is about
/// livemix rather than about something on the desk and so has nothing to be
/// named after.
///
/// A route is named by both ends with an arrow between them, which is what a
/// route is called everywhere else on the surface; there is nothing to
/// translate in an arrow.
fn raw_subject(target: api::RawTarget, global: &Global, l10n: &L10n) -> Option<String> {
    let port_name = |id: PortId| {
        global
            .ports()
            .borrow()
            .get(&id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| id.to_string())
    };

    let bus_name = |id: BusId| {
        global
            .buses()
            .borrow()
            .get(&id)
            .map(|b| b.name.clone())
            .unwrap_or_else(|| id.to_string())
    };

    Some(match target {
        api::RawTarget::Global => return None,
        api::RawTarget::Session => l10n.text("window-raw-session").to_string(),
        api::RawTarget::Port { id } => port_name(id),
        api::RawTarget::Bus { id } => bus_name(id),
        api::RawTarget::Dca { id } => global
            .dcas()
            .borrow()
            .get(&id)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| id.to_string()),
        api::RawTarget::Send { bus, port } => format!("{} → {}", port_name(port), bus_name(bus)),
        api::RawTarget::BusOutput { bus, port } => {
            format!("{} → {}", bus_name(bus), port_name(port))
        }
        api::RawTarget::DirectOut { from, to } => {
            format!("{} → {}", port_name(from), port_name(to))
        }
        api::RawTarget::Plugin { host, id } => {
            let plugins = global.plugins().borrow();

            let kind = plugins
                .chain(host)
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.kind.label().to_owned())
                .unwrap_or_else(|| id.to_string());

            drop(plugins);

            let host = match host {
                ChainHost::Port { id } => port_name(id),
                ChainHost::Bus { id } => bus_name(id),
            };

            l10n.msg("window-raw-plugin", &args([("kind", kind), ("host", host)]))
        }
        api::RawTarget::Track { id } => global
            .tracks()
            .borrow()
            .get(&id)
            .map(|t| t.name.clone())
            .unwrap_or_else(|| id.to_string()),
        api::RawTarget::Snippet { id } => {
            l10n.msg("window-raw-take", &args([("id", id.to_string())]))
        }
        api::RawTarget::Recording { id } => {
            l10n.msg("window-raw-recording", &args([("id", id.to_string())]))
        }
    })
}

/// A raw window's aim as a stable string, for the key the virtual DOM matches
/// windows by. Identifiers only, since two rows may well be named the same.
fn raw_token(target: api::RawTarget) -> String {
    match target {
        api::RawTarget::Global => "global".to_owned(),
        api::RawTarget::Session => "session".to_owned(),
        api::RawTarget::Port { id } => format!("port:{id}"),
        api::RawTarget::Bus { id } => format!("bus:{id}"),
        api::RawTarget::Dca { id } => format!("dca:{id}"),
        api::RawTarget::Send { bus, port } => format!("send:{bus}:{port}"),
        api::RawTarget::BusOutput { bus, port } => format!("bus-out:{bus}:{port}"),
        api::RawTarget::DirectOut { from, to } => format!("direct:{from}:{to}"),
        api::RawTarget::Plugin { host, id } => match host {
            ChainHost::Port { id: port } => format!("plugin:port:{port}:{id}"),
            ChainHost::Bus { id: bus } => format!("plugin:bus:{bus}:{id}"),
        },
        api::RawTarget::Track { id } => format!("track:{id}"),
        api::RawTarget::Snippet { id } => format!("snippet:{id}"),
        api::RawTarget::Recording { id } => format!("recording:{id}"),
    }
}

/// Which of the three docks a window lives in when it is not floating.
///
/// The sides are given a share of the viewport each and hold panels; the centre
/// takes everything they leave over and is where the mixer lives, which is what
/// makes it the surface rather than a panel beside one.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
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
    /// of its own (it is bounded by the two the sides bring), so it answers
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
    /// undocking by dragging impossible: a window came out of a dock and was
    /// immediately over the region that would put it straight back. The centre
    /// provides that deadzone by claiming only its top and bottom edges, which
    /// leaves the whole middle of the screen free to drag through. That is why
    /// the sides do not need to be narrow: each takes the entire strip it
    /// occupies, so a window is dropped into one by pulling it roughly over
    /// where it is going rather than all the way to the edge of the screen.
    ///
    /// The centre's two edges are not alike, which is why there are two numbers:
    /// `near` is its top and `far` its bottom, which has nothing to aim at and
    /// stays the bare deadzone edge. A side dock has one edge and uses `near`
    /// for it.
    ///
    /// **What the top band is actually for is a centre with nothing in it**, and
    /// the gap above a centre that has something. A titlebar is asked before any
    /// of this (see [`WindowManager::dock_target_at`]) and answers over the whole
    /// of itself, so where a box is standing there the band reaches only as far
    /// as the workspace's own padding above it — which is the gap, and is what
    /// standing a second box over the first is aimed at.
    fn contains_pointer(self, rect: &DragRect, x: f64, y: f64, near: f64, far: f64) -> bool {
        if !rect.contains(x, y) {
            return false;
        }

        match self {
            DockSide::Left => x <= rect.left + near,
            DockSide::Right => x >= rect.right - near,
            DockSide::Center => y <= rect.top + near || y >= rect.bottom - far,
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
/// each falls back to its default: a surface that came up in the shipped
/// arrangement while claiming to be the one that was stored.
///
/// Version 6 is the windows leaving this payload for a row each. What is left
/// here does not overlap with what version 5 held at all, so an older payload is
/// not merely read incompletely: it describes an arrangement that is no longer
/// stored in one place. Databases from before it had the row deleted outright,
/// by a migration since removed.
const LAYOUT_VERSION: u32 = 6;

/// Bumped when one window's stored row would be read wrongly. It is versioned
/// separately from the workspace holding it, because the two are separate rows
/// now and a change to one is not a change to the other.
///
/// Version 2 is two changes that a version 1 row would be read wrongly for, not
/// merely incompletely.
///
/// A mixer is named by identifier rather than by position: the numbers a version
/// 1 row holds are decimal and an identifier is base64, so every stored mixer
/// would fail to parse and fall back to the first one: a workspace that had two
/// of them coming back as one window claiming to be both.
///
/// And a side dock is a column of *stacks* rather than of panels each keeping
/// its own height. `dock_height` is gone, and what took its place is a share of
/// the side belonging to a whole stack; read as one, a row of panels that were
/// sized to fit a dock together would each be claiming that many percent of it.
/// `minimized` went with it (there is nothing to minimize when a window opens
/// as a tab of what is already there), and a row still carrying it would be a
/// window drawn as a title with nothing able to put it back.
const WINDOW_VERSION: u32 = 2;

/// What a press is asking of a window.
///
/// An explicit choice rather than a sentinel, because the two are genuinely
/// different intentions: a button that stands for a window toggles it, while a
/// press that *names what to look at* (the routes for this port, this effect)
/// has asked to see that thing, and a window already up is not an answer to
/// close it.
/// **Not `Copy`**, since one of these names a device by the string it is
/// published under. Behind an `Rc` rather than a `String` for the reason
/// [`Press::Retarget`] is behind one: a press is cloned into a message of every
/// component that can make one, and the name of a Windows endpoint is a GUID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Press {
    /// Open it, or put it away if it is already up.
    Toggle,
    /// Open it, whatever it was doing.
    Show,
    /// Put it away, whatever it was doing.
    ///
    /// Not a toggle: this is asked by things that are *finished* with a window
    /// (its close button, or an action that consumed what it was showing), and a
    /// toggle arriving when the window is somehow already closed would reopen
    /// the very thing being dismissed.
    Close,
    /// Open the edit window on one particular strip.
    ShowConfig(ConfigTarget),
    /// Open the session window on one particular session.
    ShowSession(SessionId),
    /// Open the inspector on one particular thing; see [`Inspecting`].
    Inspect(Inspecting),
    /// Open the settings window on the page that configures one device, with
    /// that device already picked.
    ///
    /// **The device by name, because that is what a device *is* to every layer
    /// that has an opinion about it**: the health reading names one, the picker
    /// on the audio page names one, and the stored per-device period is keyed by
    /// one. An index into whatever list happened to be on screen would be a
    /// press that lands on a different endpoint the moment something is plugged
    /// in.
    ShowDevice(Rc<str>),
    /// Replace the pressed window with another, in its place.
    ///
    /// What a filter names is the window's identity, so narrowing one to a port
    /// is not a setting being changed; it is a different window. This is how it
    /// is nonetheless done *in place*: the old one goes, the new one takes the
    /// box it was occupying, and what the eye sees is one panel that changed
    /// what it is showing.
    Retarget(WindowKind),
}

/// What the inspector was asked to show.
///
/// **One question with two answers, rather than two aims that can both be
/// set.** A press naming an object wants it opened *among everything around
/// it* — that is what the rules window's way out to this window is for — where
/// a press naming a rule wants everything else gone. Held apart, a stale reveal
/// would sit behind a fresh filter that had just hidden the very row it scrolls
/// to; as one value, the last press is the aim and the other is put down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Inspecting {
    /// One graph object, opened and scrolled to with the rest of the list
    /// standing around it.
    Object(GlobalId),
    /// A rule, written into the field that narrows the list, so what is left is
    /// what the rule catches.
    ///
    /// Text rather than an [`api::Rule`], because what it is put into is a
    /// field: a rule handed over as a tree would be printed into the field by
    /// whoever received it, and then two spellings of one rule would be the
    /// difference between a filter somebody typed and the same filter arriving
    /// from a press.
    Rule(Rc<str>),
}

/// Which of the deliberately-opened windows are open, and how to open one.
///
/// The analyzer's presence is derived from state (it is up whenever something
/// is being analyzed) and the mixer's is not a question at all, but everything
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
    /// What the inspector was last asked to show, and the press that asked.
    /// Transient like `shown` and unlike `config`: a graph id is this run of the
    /// daemon's, and a rule tried out in that window is a question somebody
    /// asked once, so there is nothing here worth storing.
    inspect: Option<(Inspecting, u64)>,
    /// The device the settings window was last asked to configure, kept here for
    /// exactly the reason `config` is: there is one settings window, so what it
    /// is aimed at cannot be kept beside a window that may not exist yet.
    device: Option<Rc<str>>,
    /// The window a press just replaced, and what replaced it, so the manager
    /// can hand the new one the box the old one was in. Read once, by the one
    /// thing that acts on it, like `config`.
    ///
    /// **Behind a pointer, unlike everything else here.** A `WindowKind` carries
    /// whatever the window is aimed at — a routing filter is four identifiers —
    /// and this context is cloned into a message of every component that reads
    /// it, so a pair of them inline is a `Msg` an order of magnitude larger than
    /// any other variant in eight enums. Read once and rarely set: exactly what
    /// a pointer is for.
    retarget: Option<Rc<(WindowKind, WindowKind)>>,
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
    // Every argument is one of the things this context carries; see the
    // fields above, which are the same list.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        open: Rc<BTreeSet<WindowKind>>,
        revision: u64,
        config: Option<ConfigTarget>,
        session: Option<SessionId>,
        inspect: Option<(Inspecting, u64)>,
        device: Option<Rc<str>>,
        retarget: Option<Rc<(WindowKind, WindowKind)>>,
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
            device,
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
    ///
    /// A press that asks to *see* something goes through [`Self::show`] whoever
    /// made it, because that is where "one window per thing that filters" is
    /// kept: a titlebar button opening the rules behind these links is the same
    /// request as a cell opening the rule behind one, and a route round it is a
    /// second rules window.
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
    ///
    /// **A window that filters is one window.** Where one is already open on
    /// another part of the same thing, this is that window being navigated
    /// rather than a second one opening beside it: the box, the dock and the
    /// place in the column are the window's, and what a press like this changes
    /// is only what is in them. See [`WindowKind::same_window`].
    ///
    /// Which also makes the widening presses work without knowing they are
    /// widening: the toolbar asks for the whole of a side, and a window
    /// narrowed to one port answers it by going back to the whole.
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
    ///
    /// What a button standing for a window is lit by, and not the same question
    /// as [`Self::contains`]: a links window narrowed to one port is still the
    /// links window, and a toolbar that said otherwise would be offering to
    /// open what is already on screen.
    #[inline]
    pub(crate) fn showing(&self, id: WindowKind) -> bool {
        self.open.iter().any(|open| open.same_window(id))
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
    /// them. Opening the rail is its own press; see [`Self::toggle`].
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
        self.press(
            WindowKind::Inspector,
            Press::Inspect(Inspecting::Object(id)),
        );
    }

    /// Narrow the inspector to what one rule catches, opening it if it is not
    /// up.
    ///
    /// The other half of [`OpenWindows::inspect`], and a press rather than a
    /// setting for the same reason: something elsewhere has named what to look
    /// at, and this is the window that answers.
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

    /// Show one device's settings, opening the window if it is not up.
    ///
    /// Opens rather than toggles, for the reason [`OpenWindows::edit`] does: a
    /// press beside a *different* device is asking to configure that one, and a
    /// toggle would put the window away in front of somebody who had just asked
    /// to see it.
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
    pub(crate) fn is_open(&self, host: ChainHost) -> bool {
        self.open.contains(&WindowKind::Plugins(host))
    }

    #[inline]
    pub(crate) fn contains(&self, id: WindowKind) -> bool {
        self.open.contains(&id)
    }

    /// Make the open windows match a saved layout exactly.
    ///
    /// **Said every time, never compared against what this context holds.** The
    /// context is what the app last handed *down*, which is a round trip behind
    /// whatever the manager has just worked out: two publications in one pass —
    /// which is exactly what joining a session is, the shipped arrangement and
    /// then the session's own — leave the second one looking identical to the
    /// stale value and dropped, so the app is left holding the first. The app
    /// drops a set equal to the one it already has, which is where this belongs:
    /// it is the only side of the round trip that knows what it holds.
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
            // Wider than tall: a surface is read across, like the run of strips
            // it is usually made of.
            WindowKind::Surface(_) => (720.0, 560.0),
            WindowKind::Routing(_) | WindowKind::Graph(_) => (1024.0, 640.0),
            // Wide enough for a rule and the ports it matches without either
            // wrapping: a rule is read as one line, and so is a match.
            WindowKind::Rules(_) => (640.0, 640.0),
            // Taller than it is wide: it is a list read down, and a property
            // value is a line of text that would rather wrap than be cut.
            WindowKind::Inspector => (560.0, 720.0),
            // Wide, because a line of a log is a line: a stamp, a level, a
            // target and then a sentence, and one that wraps is one whose
            // columns stop lining up. Deep enough that a fault and what led to
            // it are on screen together.
            WindowKind::Logs => (896.0, 560.0),
            // As wide as the inspector: a row is a control's name, a device, a
            // message and a mode, and a column of those wrapped is a table that
            // can no longer be read down.
            WindowKind::Midi => (896.0, 480.0),
            // The log's shape, because the bottom half of it *is* a log — a
            // stamp, a device, a reading and the bytes it was read from. Deeper
            // than the log, since what is above the list is a table of every
            // control every surface has touched and it grows as somebody works.
            WindowKind::MidiMonitor => (896.0, 640.0),
            WindowKind::Controllers => (720.0, 560.0),
            // The same shape, and for the same reason: a key against a payload,
            // read down. Wider, because a payload is JSON on one line.
            WindowKind::Raw(_) => (672.0, 720.0),
            WindowKind::Rta => (672.0, 608.0),
            // Wide, because a lane is a stretch of time read across, and only
            // as tall as it needs to be: lanes stack, and the ruler above them
            // is one row however many there are.
            WindowKind::Tracks => (1024.0, 480.0),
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
            ..WinUi::default()
        }
    }

    /// A stable identity for the virtual DOM.
    ///
    /// Without one, Yew reconciles a list of windows *by position*: a dock whose
    /// contents shift (a box changing which tab is up, a drop slot appearing
    /// mid-drag) has every window after the change diffed against a different
    /// window's markup, and the whole run re-rendered to sort it out. Keyed,
    /// each is matched against itself and the ones that did not move are left
    /// alone.
    ///
    /// Derived from the identity rather than from a counter, because that is
    /// exactly what has to be stable across renders: two routing windows on
    /// different parts of the graph are different windows and must not be
    /// reconciled against each other.
    fn key(self) -> AttrValue {
        match self {
            WindowKind::Mix(view) => AttrValue::from(format!("mix:{view}")),
            WindowKind::Surface(id) => AttrValue::from(format!("surface:{id}")),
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
            WindowKind::Rules(RulesFilter::Control) => AttrValue::Static("rules:control"),
            WindowKind::Inspector => AttrValue::Static("inspector"),
            WindowKind::Logs => AttrValue::Static("logs"),
            WindowKind::Midi => AttrValue::Static("midi"),
            WindowKind::MidiMonitor => AttrValue::Static("midi-monitor"),
            WindowKind::Controllers => AttrValue::Static("controllers"),
            WindowKind::Raw(target) => AttrValue::from(format!("raw:{}", raw_token(target))),
            WindowKind::Dsp => AttrValue::Static("dsp"),
            WindowKind::Graph(graph) => AttrValue::from(format!(
                "graph:{}:{}",
                match graph.direction {
                    Direction::Input => "in",
                    Direction::Output => "out",
                },
                graph.port,
            )),
            WindowKind::Routing(filter) => AttrValue::from(format!(
                "routing:{}:{}:{}",
                filter.from,
                filter.to,
                match filter.bus {
                    Some(bus) => bus.to_string(),
                    None => String::new(),
                },
            )),
            WindowKind::Plugins(ChainHost::Port { id }) => {
                AttrValue::from(format!("plugins:port:{id}"))
            }
            WindowKind::Plugins(ChainHost::Bus { id }) => {
                AttrValue::from(format!("plugins:bus:{id}"))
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
    ///
    /// `None` for a window that is not filtered, either because it already
    /// shows all of what it is about, or because it has nothing to filter.
    fn unfiltered(self) -> Option<Self> {
        match self {
            WindowKind::Routing(filter) if filter != RoutingFilter::default() => {
                Some(WindowKind::Routing(RoutingFilter::default()))
            }
            WindowKind::Rules(rules) if rules != RulesFilter::All => {
                Some(WindowKind::Rules(RulesFilter::All))
            }
            WindowKind::Graph(graph) if !graph.port.is_empty() => {
                Some(WindowKind::Graph(GraphFilter::side(graph.direction)))
            }
            // The machine's own settings, which is where the raw window started
            // and the one row that is about livemix rather than about one thing
            // on the desk.
            WindowKind::Raw(target) if target != api::RawTarget::Global => {
                Some(WindowKind::Raw(api::RawTarget::Global))
            }
            _ => None,
        }
    }

    /// Whether two of these are the same window showing something else.
    ///
    /// **A filter says what a window is showing, and there is one window per
    /// thing that filters.** Opening the routes for another port, another side
    /// of the graph or another rule navigates the window already up rather than
    /// standing a second one beside it, which is what [`OpenWindows::show`] does
    /// with this. A window keeps its box, its dock and its place in the column
    /// across such a move, because it is the same window; see
    /// [`Press::Retarget`].
    ///
    /// The graph is the one that is not a singleton, and deliberately: livemix's
    /// inputs are wired *from* the graph and its outputs *to* it, so the two
    /// sides are two matrices and two windows, one on either side of the
    /// surface. Everything else here answers for itself, so a kind with nothing
    /// to filter is simply the same window as itself.
    fn same_window(self, other: Self) -> bool {
        match (self, other) {
            (WindowKind::Routing(_), WindowKind::Routing(_)) => true,
            (WindowKind::Rules(_), WindowKind::Rules(_)) => true,
            (WindowKind::Raw(_), WindowKind::Raw(_)) => true,
            (WindowKind::Graph(a), WindowKind::Graph(b)) => a.direction == b.direction,
            (a, b) => a == b,
        }
    }

    /// The dock a window belongs to when it is docked.
    ///
    /// The centre is for whatever wants the whole of the room: the mixer, which
    /// is the surface rather than a panel beside it, and the wide matrices,
    /// which are tables read across and would either be squeezed by a side dock
    /// or squeeze the mixer from one. They take turns there as tabs, which is
    /// what the centre does with more than one thing in it, and is the right
    /// reading of them, since a matrix is looked *at* rather than worked
    /// alongside.
    ///
    /// Nothing opens floating any more. Windows float by being dragged out, so
    /// that where a window opens is somewhere it can be put back to rather than
    /// a position it was dropped at with nothing to dock it against.
    ///
    /// **The two sides of the graph are the exception, and they are one
    /// exception rather than two**: what the graph sends *in* opens on the left
    /// and what livemix sends *out* opens on the right, so the patchbay reads
    /// across the workspace in the direction the signal travels, with the
    /// surface in the middle of it. There is one window per side now (see
    /// [`Self::same_window`]), so each of them is a panel that stays where it
    /// was put rather than one of an unknown number of tabs. That is the same
    /// reading a sends mixer is given; see [`WindowManager::dock_for`].
    fn default_dock(self) -> DockSide {
        match self {
            WindowKind::Graph(graph) => match graph.direction {
                Direction::Input => DockSide::Left,
                Direction::Output => DockSide::Right,
            },
            // The centre, taking its turn as a tab beside the mixers: a surface
            // is the thing being worked, not a panel beside it.
            //
            // The rules go there too, beside the routing matrix rather than in a
            // column at the side: both are read as a table of what is wired to
            // what, and a rule is a line that would rather be read whole than
            // wrapped into a panel a strip wide.
            WindowKind::Mix(_)
            | WindowKind::Surface(_)
            | WindowKind::Routing(_)
            | WindowKind::Rules(_)
            // A ruler is only readable if the whole of it is on screen at once,
            // which is the same reason the matrices are here.
            | WindowKind::Tracks
            // And a log line is a line: a stamp, a level, a target and a
            // sentence, which in a panel a strip wide is four wrapped rows
            // whose columns no longer line up with the ones above them.
            | WindowKind::Logs
            // And a mapping is a row of four columns, for the same reason.
            | WindowKind::Midi
            // And a message is a line: a stamp, a device, a reading and the
            // bytes, which is the log's argument exactly.
            | WindowKind::MidiMonitor
            // And a surface is a row of a table: a name, a colour, and its two
            // sides, which is the same shape read across.
            | WindowKind::Controllers
            => DockSide::Center,
            _ => DockSide::Right,
        }
    }

    /// The icon this window wears wherever it is named: in its own titlebar, on
    /// its tab, and on the toolbar button that opens it.
    ///
    /// One answer rather than three, so the button you press and the thing that
    /// appears cannot come to wear different pictures.
    pub(crate) fn icon(self) -> &'static str {
        match self {
            WindowKind::Mix(_) => "adjustments-vertical",
            WindowKind::Surface(_) => "squares-2x2",
            WindowKind::Rta => "chart-bar",
            // A strip of film: lanes of takes laid out along a length of time,
            // which is exactly what the window is.
            WindowKind::Tracks => "film",
            WindowKind::Config => "adjustments-vertical",
            // The same chip the toolbar's indicator wears, which is the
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
            // A page of writing, which is what a log is and what the file it is
            // the tail of holds. Not the inspector's list: both are read down,
            // and which of the two a button opens is exactly what an icon
            // answers.
            WindowKind::Logs => "document-text",
            WindowKind::Midi => "musical-note",
            // What a signal *is*, which is what tells this from the mappings
            // window beside it: that one is a list of what livemix listens for
            // and wears the note, and this is the traffic itself.
            WindowKind::MidiMonitor => "signal",
            // The picture a control surface wears wherever one is named.
            WindowKind::Controllers => "adjustments-horizontal",
            // What is in the database, which is what a stack of discs has meant
            // for as long as there have been databases. Not the inspector's
            // list: both show a name against a value, and the question of which
            // of the two a button opens is exactly what an icon answers.
            WindowKind::Raw(_) => "circle-stack",
            // The chain and one link of it wear the same picture, since the
            // second is opened from the first and the pair is one subject.
            WindowKind::Plugins(_) | WindowKind::Plugin(..) => "puzzle-piece",
            WindowKind::Routing(_) => "arrows-right-left",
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
    /// opening another is a press on the toolbar rather than something you
    /// need an existing mixer to reach.
    fn closable(self) -> bool {
        true
    }

    /// The title shown in the window's titlebar.
    ///
    /// A routing window is titled after what it is filtered to, because that is
    /// what tells two of them apart: this is the one thing the address bar used
    /// to say and now nothing else does.
    fn title(self, global: &Global, l10n: &L10n) -> AttrValue {
        match self {
            WindowKind::Mix(_) => l10n.text("window-mix"),
            WindowKind::Surface(_) => l10n.text("window-surface"),
            WindowKind::Rta => l10n.text("window-rta"),
            WindowKind::Tracks => l10n.text("window-tracks"),
            WindowKind::Settings => l10n.text("window-settings"),
            WindowKind::Config => l10n.text("window-config"),
            WindowKind::Dsp => l10n.text("window-dsp"),
            WindowKind::Session => l10n.text("window-session"),
            WindowKind::Inspector => l10n.text("window-inspector"),
            WindowKind::Logs => l10n.text("window-logs"),
            WindowKind::Midi => l10n.text("window-midi"),
            WindowKind::MidiMonitor => l10n.text("window-midi-monitor"),
            WindowKind::Controllers => l10n.text("window-controllers"),
            // Named after the row it is showing, the way the links window is
            // named after the port: that is what tells two of them apart, and it
            // is the one window whose subject can be anything on the desk.
            WindowKind::Raw(target) => match raw_subject(target, global, l10n) {
                Some(name) => AttrValue::from(l10n.msg("window-raw-of", &args([("name", name)]))),
                None => l10n.text("window-raw"),
            },
            // Named after what it is showing, the way the links window is: that
            // is what says which part of the graph is under the title, now that
            // it is one window that navigates rather than one window per part.
            //
            // A rule is named after the port it is on as well, since that is
            // what a rule is *about*; what tells the two titles apart is the
            // word, because "the rules on this port" and "one of them" are
            // different things to be looking at.
            WindowKind::Rules(rules) => {
                let (key, port) = match rules {
                    RulesFilter::All => return l10n.text("window-rules"),
                    // Named rather than aimed: the section is the whole of what
                    // it shows, so there is no subject to put after the word.
                    RulesFilter::Control => return l10n.text("window-rules-control"),
                    RulesFilter::Port(port) => ("window-rules-port", port),
                    RulesFilter::Link(link) => {
                        let links = global.graph_links().borrow();

                        let Some(gl) = links.get(&link) else {
                            return l10n.text("window-rules");
                        };

                        ("window-rules-link", gl.port)
                    }
                };

                let ports = global.ports().borrow();
                let name = ports.get(&port).map(|p| p.name.as_str()).unwrap_or("?");

                AttrValue::from(l10n.msg(key, &args([("name", name)])))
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

                AttrValue::from(l10n.msg(
                    "window-graph-port",
                    &args([("side", &*l10n.text(side)), ("name", name)]),
                ))
            }
            WindowKind::Routing(filter) => {
                // Titled after the effect and the strip it runs on, exactly as
                // the effect's own window is: that pair is what tells two of
                // these apart.
                if let Some((host, plugin_id)) = filter.effect {
                    let plugins = global.plugins().borrow();

                    let Some(plugin) = plugins.chain(host).iter().find(|p| p.id == plugin_id)
                    else {
                        return l10n.text("window-routing");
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
                        &args([("kind", plugin.kind.label().to_owned()), ("host", name)]),
                    ));
                }

                if let Some(bus_id) = filter.bus {
                    let buses = global.buses().borrow();
                    let name = buses.get(&bus_id).map(|b| b.name.as_str()).unwrap_or("?");

                    return AttrValue::from(
                        l10n.msg("window-routing-bus", &args([("name", name)])),
                    );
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

                AttrValue::from(l10n.msg(
                    "window-routing-port",
                    &args([("direction", direction.port_name()), ("name", name)]),
                ))
            }
            WindowKind::Plugins(ChainHost::Port { id }) => {
                let ports = global.ports().borrow();
                let direction = ports.get(&id).map(|p| p.direction.long()).unwrap_or("?");
                let name = ports.get(&id).map(|p| p.name.as_str()).unwrap_or("?");

                AttrValue::from(l10n.msg(
                    "window-fx-port",
                    &args([("direction", direction), ("name", name)]),
                ))
            }
            WindowKind::Plugins(ChainHost::Bus { id }) => {
                let buses = global.buses().borrow();
                let name = buses.get(&id).map(|b| b.name.as_str()).unwrap_or("?");

                AttrValue::from(l10n.msg("window-fx-bus", &args([("name", name)])))
            }
            // Titled after the effect *and* the strip it runs on, because that
            // is what tells two of these apart, and the pair is what a press on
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

                AttrValue::from(l10n.msg(
                    "window-fx-plugin",
                    &args([("kind", plugin.kind.label().to_owned()), ("name", name)]),
                ))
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
    /// Which dock the window sits in. Kept while floating so that docking it
    /// again puts it back where it came from.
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
    /// Which box this window shares with others, when it shares one.
    ///
    /// `None` is a window in a box of its own, which is what every window is
    /// until one is dropped onto another's titlebar. Windows naming the same
    /// region take turns in one box, exactly as the centre's tabs always have:
    /// the centre is no longer a special case, it is simply the dock a region
    /// usually fills.
    ///
    /// A region is the set of windows naming it and nothing besides: there is no
    /// row for one, nothing to keep in step with the windows in it, and a region
    /// down to its last window is that window alone again. Everything about
    /// *where* the box is (the dock, the order in it, the share of it, the
    /// floating geometry) is still each window's own field, written to every
    /// member together, because a box is only one box for as long as its
    /// windows agree about where it is.
    region: Option<api::RegionId>,
    /// This region's share of the side dock it is in, as a percentage.
    ///
    /// `None` takes an equal share of whatever the regions with a share of their
    /// own leave over, which is what every stack is until a divider between two
    /// of them is dragged. It was a height in pixels per *window*, back when a
    /// side dock was a column of panels each keeping its own; a stack fills the
    /// side now, and what a divider moves is where two of them meet.
    share: Option<f64>,
    /// Whether the window is filling the whole workspace. Kept apart from
    /// `floating` so that unmaximizing puts it back exactly where it was rather
    /// than leaving it loose in the middle of the screen.
    maximized: bool,
    /// Position among the windows of the dock, running across every box in it.
    ///
    /// One number doing two jobs: the boxes are ordered by the first of these in
    /// each, and the tabs within a box by their own. See [`order_in_dock`] for
    /// why that is one field rather than two. Independent of `z`, which only
    /// says which tab is up and which floating box is in front.
    dock_order: u32,
    /// Relative stacking order. Larger values are in front.
    z: u32,
    /// Whether a hand has ever decided where this window goes.
    ///
    /// **This is what says a window may be placed, and it is not the same
    /// question as whether the window has a record.** A record is made the
    /// moment anything asks the manager about a window — aiming the sidechain
    /// grid at a detector, choosing an effect in a rail, setting the analyzer's
    /// ballistics — and each of those conjures one carrying nothing but
    /// `default_ui`: `region: None`, `dock_order: 0`. A window opened against
    /// such a record used to count as already placed, so it stood up as a box of
    /// its own at the top of the column and pushed what was there down, which is
    /// the one arrangement opening a window is never supposed to make.
    ///
    /// So a window is placed on *every* open until somebody moves it, and after
    /// that it is left exactly where they put it. That is what makes closing a
    /// panel and opening it again land it back on the tabs it opens in rather
    /// than wherever the last arrangement happened to leave it, without also
    /// dragging a window somebody deliberately parked out of the dock they
    /// parked it in.
    ///
    /// Only the gestures that *aim* a window set it — a drop, a pop-out, the
    /// dock button — and never [`WindowManager::place_in_dock`] itself, which is
    /// the automatic placement this is here to keep repeating. Resizing is not
    /// one of them, for the reason [`WindowManager::misplaced`] does not count it
    /// either: a divider dragged is not a window moved. Nor is it carried to the
    /// rest of a box by [`WindowManager::set_group_ui`], unlike everything about
    /// *where* that box is: it is a fact about one window's own history, and a
    /// window that has never been touched has not been touched because another
    /// was dropped onto it.
    ///
    /// [`Msg::RestoreLayout`] clears it, which is what makes that button a way
    /// back to how the window opens rather than one more placement.
    arranged: bool,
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
    /// about the same window, one level finer: the slot, and then the part of
    /// the slot being worked on.
    section: Option<Section>,
    /// Which nodes and ports an inspector window has been toggled open or shut.
    ///
    /// These name PipeWire globals rather than anything livemix owns, and a
    /// global id belongs to one *run* of the daemon: after a restart the same
    /// number is whatever object inherited it, so what comes back may be a
    /// triangle opened against something else. They are stored all the same,
    /// because the layout is the session's and the session is one arrangement
    /// looked at from however many screens are on it: what is worth having is
    /// the other screen following, and what a restart costs is one row open
    /// that nobody opened. An id that names nothing at all simply opens
    /// nothing, which is how these windows come up anyway.
    toggled: BTreeSet<GlobalId>,
    /// Which settings page is showing, for the window that has pages.
    ///
    /// These next few used to be fields of the *layout*, on the grounds that
    /// there is one of each of those windows so there is one answer. That is
    /// still true, but it is no longer a fact about identity: a window is
    /// identified by a number now and "there is one settings window" is a rule
    /// the manager keeps by looking (see [`WindowManager::find`]). So what a
    /// window is aimed at belongs to the window, like everything else about it,
    /// and changing it writes that window's row rather than the arrangement of
    /// all of them.
    settings_tab: SettingsTab,
    /// The device the settings window's audio page is aimed at, by the name it
    /// is published under.
    ///
    /// **Not stored**, unlike the tab beside it: a device name belongs to the
    /// machine livemix is running on and to what was plugged into it at the
    /// time, so a layout carrying one would put a session back showing a
    /// picker aimed at an endpoint that may not be there — or, worse, at a
    /// different one on a different machine looking through the same session.
    /// See `StoredWinUi`, which leaves it out.
    settings_device: Option<Rc<str>>,
    /// The strip the edit window is aimed at.
    config_target: Option<ConfigTarget>,
    /// The session the session window is naming.
    session_target: Option<SessionId>,
    /// Which kinds of thing a routing window is showing; see [`RoutingKinds`].
    routing_kinds: RoutingKinds,
    /// What a matrix window has opened out: which strips it routes a channel at
    /// a time, and which are showing the effects that run on them.
    ///
    /// Both matrices, from one set: a links window patches a port a channel at a
    /// time exactly as the routing matrix routes one, and it is the same
    /// question about the same strip. Each window has a row of its own, so what
    /// they share is the vocabulary rather than the answer.
    ///
    /// Here rather than in the component, like the kinds above it and like an
    /// inspecting window's `toggled`: the layout is the session's, and a session
    /// is one arrangement looked at from however many screens are on it. Somebody
    /// opening a stereo bus out on one screen is opening it on the screen beside
    /// them, which is the whole reason any of this is stored at all.
    ///
    /// A strip that has since been removed simply opens nothing, exactly as a
    /// filter naming a port that has gone draws the whole matrix.
    routing_open: BTreeSet<Opened>,
    /// What stretch of its history the DSP chart is showing, and how much of it
    /// at a time.
    dsp_view: DspView,
    /// How the analyzer's bars rise and fall.
    rta_attack: Attack,
    rta_release: Release,
    /// The analyzer sources the panel is not drawing.
    ///
    /// **Filtered, not turned off.** What a strip's analyzer toggle answers is
    /// whether the mixer is measuring that signal at all, and it belongs to the
    /// strip; this answers which of what is being measured this panel is
    /// showing, and belongs to the window. A pair drawn over the one trace you
    /// are reading is a reason to stop looking at it, not a reason to stop
    /// measuring it — and it would be somebody else's setting you spent.
    rta_hidden: BTreeSet<SampleTarget>,
    /// Which readings of the analyzer's data are showing: the bars, the
    /// waterfall, or the two of them dividing the plot.
    rta_view: RtaView,
    /// Where the seam between those two readings stands, as a fraction of the
    /// plot measured from the top. **Unset is even**, which is what two
    /// readings of one signal are worth until somebody says otherwise — the
    /// same thing `share` above means of two boxes in a dock.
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
            selected: None,
            section: None,
            toggled: BTreeSet::new(),
            settings_tab: SettingsTab::default(),
            settings_device: None,
            config_target: None,
            session_target: None,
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

/// One window of the workspace: what it shows, and everything about how it is
/// shown.
///
/// What a window *is* used to be its identity (the manager was a map keyed by
/// `WindowKind`), which meant the identity of every window changed shape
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
    /// reason this is a flag rather than the record simply being gone, and it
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
/// storable, which is the whole of why this row still exists.
///
/// It is written once, and only ever again on a version bump. That is the point
/// of it holding nothing that moves: everything that a hand can drag lives in a
/// row of its own, so the row that says "arranged" is not rewritten by the
/// dragging.
///
/// Kebab-case, like every key livemix stores. Declared on the type rather than
/// field by field so that a field added later is spelled like the ones beside
/// it without anybody having to remember.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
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
#[derive(Debug, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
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

#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
enum StoredWindowKind {
    Mix,
    /// A control surface, named in `view` as a mixer's is. A build with no name
    /// for this reads that one row as unreadable and loses that window, which is
    /// why no version bump is owed: rows are per window, and no *existing* row
    /// is read wrongly by the variant existing.
    Surface,
    /// Every recording track. Unaimed, so it stores nothing beyond being open
    /// and where it sits. No version bump for the reason `Surface` gives.
    Tracks,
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
    Dsp,
    Session,
    Rules,
    /// The rules window narrowed to MIDI devices. Unaimed — the section is the
    /// whole of what it names, so there is no identifier to store beside it.
    /// No version bump for the reason `Surface` gives.
    RulesControl,
    Inspector,
    /// Every MIDI mapping. Unaimed, so it stores nothing beyond being open and
    /// where it sits. No version bump for the reason `Surface` gives.
    Midi,
    /// What one keyed row holds, named in `raw`. No version bump is owed for
    /// the reason `Surface` gives: rows are per window, and no *existing* row is
    /// read wrongly by the variant existing.
    Raw,
    /// The tail of the server's log. Unaimed, and holding no filter: what it is
    /// showing is a mode somebody turned on to answer one question. No version
    /// bump for the reason `Surface` gives.
    Logs,
    /// What the surfaces are sending. Unaimed, and holding neither the source it
    /// is narrowed to nor whether it is following, for the reason `Logs` holds
    /// no filter: both are a mode somebody turned on to answer one question. No
    /// version bump for the reason `Surface` gives.
    MidiMonitor,
    /// Every control surface. Unaimed, and holding nothing beyond being open
    /// and where it sits: what is *in* it is stored per controller, which is
    /// the desk's rather than this window's. No version bump for the reason
    /// `Surface` gives.
    Controllers,
}

/// A routing window's filter, as stored.
///
/// Three optional fields rather than one identifier, because that is what the
/// filter is: the window is identified by what it shows, and it can be narrowed
/// on either side of the matrix as well as to a bus.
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
}

impl StoredFilter {
    fn from_filter(filter: RoutingFilter) -> Self {
        Self {
            from: (!filter.from.is_empty()).then(|| filter.from.to_string()),
            to: (!filter.to.is_empty()).then(|| filter.to.to_string()),
            bus: filter.bus.map(|bus| bus.to_string()),
            effect: filter.effect.map(StoredEffect::from_target),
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
            effect: self.effect.and_then(StoredEffect::into_target),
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
/// It carries no identifier of its own: the key it is stored under is the
/// identifier, so a payload cannot disagree with the row holding it.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct StoredWindow {
    version: u32,
    kind: StoredWindowKind,
    /// Which mixer a mix window is showing. Not an identity any more (the
    /// window's key is), but still what it shows, so it is stored like the
    /// filters below it.
    #[musli(default, skip_encoding_if = is_default)]
    view: Option<String>,
    /// Which effect of that host's chain an effect window is showing. The other
    /// half of its identity; `view` holds the host.
    #[musli(default, skip_encoding_if = is_default)]
    plugin: Option<String>,
    /// Which part of the graph a routing window is showing.
    #[musli(default, skip_encoding_if = is_default)]
    filter: Option<StoredFilter>,
    /// Which port a graph links or rules window is showing, if it is showing one
    /// rather than the whole of its side.
    #[musli(default, skip_encoding_if = is_default)]
    port: Option<String>,
    /// Which rule a rules window is showing, when it is narrowed to one. Beside
    /// `port` rather than instead of it, because they are two of the three
    /// things such a window can be showing; see [`RulesFilter`].
    #[musli(default, skip_encoding_if = is_default)]
    link: Option<String>,
    /// Which keyed row a raw window is showing. Its own field rather than a
    /// reuse of `port`, because a row is named by anything from nothing at all
    /// to a pair of identifiers.
    ///
    /// **The wire type itself**, where the two aims beside it ([`ConfigTarget`],
    /// the sidechain pair) get a `Stored*` shape of their own. Those are
    /// crate-local types with no encoding at all, so one had to be written; a
    /// [`api::RawTarget`] already says how it is written down, in named variants
    /// that are the same words the wire uses. A second spelling of it here would
    /// be one more thing to keep in step, and the first thing to drift.
    #[musli(default, skip_encoding_if = is_default)]
    raw: Option<api::RawTarget>,
    /// Whether a window that is opened by a press is open. The RTA's presence
    /// remains derived from whether any mixer strip has analysis enabled and
    /// the mixer is simply always there, so those two are the windows this says
    /// nothing about.
    #[musli(default, skip_encoding_if = is_default)]
    open: bool,
    #[musli(default, skip_encoding_if = is_default)]
    floating: bool,
    #[musli(default, skip_encoding_if = is_default)]
    dock: DockSide,
    /// The box this window shares with others, when it shares one. See
    /// [`WinUi::region`].
    #[musli(default, skip_encoding_if = is_default)]
    region: Option<String>,
    #[musli(default, skip_encoding_if = is_default)]
    maximized: bool,
    #[musli(default, skip_encoding_if = is_default)]
    x: f64,
    #[musli(default, skip_encoding_if = is_default)]
    y: f64,
    /// The box a floating window is given, which a docked one keeps for when it
    /// is pulled back out. **Written whatever it says**, unlike everything
    /// around it: what a window that has never been sized comes up at is its
    /// *kind's* size (`WindowKind::default_ui`), and an envelope has no way to
    /// say "the one for this kind": absent would have to mean zero, and a
    /// window zero wide is one that cannot be found again.
    width: f64,
    height: f64,
    #[musli(default, skip_encoding_if = is_default)]
    sized: bool,
    /// This window's region's share of its side dock. See [`WinUi::share`].
    #[musli(default, skip_encoding_if = is_default)]
    share: Option<f64>,
    #[musli(default, skip_encoding_if = is_default)]
    dock_order: u32,
    #[musli(default, skip_encoding_if = is_default)]
    z: u32,
    /// Whether a hand has ever decided where this window goes. See
    /// [`WinUi::arranged`].
    ///
    /// Absent reads as never, which is what a row written by a build from before
    /// this existed says: such a window is placed once more the next time it is
    /// opened, and stays wherever it is put after that. No version bump for it,
    /// since a payload missing this is read as exactly what it meant — the
    /// arrangement itself is still whatever was stored, and all this decides is
    /// whether the next open leaves it alone.
    #[musli(default, skip_encoding_if = is_default)]
    arranged: bool,
    /// The effect a plugin window is editing. See [`WinUi::selected`].
    #[musli(default, skip_encoding_if = is_default)]
    selected: Option<String>,
    /// Which of that effect's sections is being worked on, when it has any. See
    /// [`WinUi::section`].
    #[musli(default, skip_encoding_if = is_default)]
    section: Option<StoredSection>,
    /// What an inspecting window has open. See [`WinUi::toggled`].
    ///
    /// Plain numbers rather than the strings the other identifiers are written
    /// as, because that is what a PipeWire global *is*: it prints as one
    /// everywhere else (`pw-dump`, the inspector's own rows), and a stored
    /// arrangement that can be read against those by eye is worth more than one
    /// spelled like the ids livemix hands out itself.
    #[musli(default, skip_encoding_if = is_default)]
    toggled: Vec<u32>,
    /// What the window is aimed at. Each of these belonged to the layout while
    /// "there is one of that window" was a fact about identity; see
    /// [`WinUi::settings_tab`].
    #[musli(default, skip_encoding_if = is_default)]
    settings_tab: SettingsTab,
    #[musli(default, skip_encoding_if = is_default)]
    config_target: Option<StoredConfigTarget>,
    #[musli(default, skip_encoding_if = is_default)]
    session_target: Option<String>,
    /// How much of the graph a routing window is drawing. Absent is all of it,
    /// which is what [`RoutingKinds`]'s own default says and what a row written
    /// before this existed meant.
    #[musli(default, skip_encoding_if = is_default)]
    routing_kinds: RoutingKinds,
    /// What a routing window has opened out; see [`WinUi::routing_open`]. Stored
    /// as the live type itself, for the reason `rta_hidden` below is: every
    /// variant of it is a spelled-out name over an identifier that writes itself
    /// out, so the row says what it holds. Absent is a matrix with nothing
    /// opened, which is what a row written before this existed meant and what a
    /// window that has never been pressed shows.
    #[musli(default, skip_encoding_if = is_default)]
    routing_open: BTreeSet<Opened>,
    #[musli(default, skip_encoding_if = is_default)]
    dsp_view: DspView,
    #[musli(default, skip_encoding_if = is_default)]
    rta_attack: Attack,
    #[musli(default, skip_encoding_if = is_default)]
    rta_release: Release,
    /// Stored as the `api` type itself, where its neighbours above get a
    /// `Stored*` shape of their own. Those are crate-local types named by
    /// numbers that mean nothing without the word beside them; a
    /// [`SampleTarget`] is already a tagged enum with a spelled-out name per
    /// variant and identifiers that write themselves out, so what lands in the
    /// row is the same thing the wire carries and reads as what it is.
    #[musli(default, skip_encoding_if = is_default)]
    rta_hidden: BTreeSet<SampleTarget>,
    #[musli(default, skip_encoding_if = is_default)]
    rta_view: RtaView,
    #[musli(default, skip_encoding_if = is_default)]
    rta_split: Option<f64>,
}

/// An equalizer's section, as stored.
///
/// A shape of its own rather than the [`Section`] it stands for, for the reason
/// [`StoredEffect`] is one: what is stored is a format this build has
/// to go on reading, and a band is named by a number that means nothing without
/// the word beside it.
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
    fn from_window(window: &Window) -> Self {
        let Window { kind, ui, open } = window;
        let (ui, open) = (ui.clone(), *open);

        let mut filter = None;
        let mut port = None;
        let mut link = None;
        let mut plugin = None;
        let mut raw = None;

        let (kind, view) = match *kind {
            WindowKind::Mix(view) => (StoredWindowKind::Mix, Some(view.to_string())),
            WindowKind::Surface(id) => (StoredWindowKind::Surface, Some(id.to_string())),
            WindowKind::Rta => (StoredWindowKind::Rta, None),
            WindowKind::Tracks => (StoredWindowKind::Tracks, None),
            WindowKind::Settings => (StoredWindowKind::Settings, None),
            WindowKind::Config => (StoredWindowKind::Config, None),
            WindowKind::Dsp => (StoredWindowKind::Dsp, None),
            WindowKind::Session => (StoredWindowKind::Session, None),
            WindowKind::Inspector => (StoredWindowKind::Inspector, None),
            WindowKind::Logs => (StoredWindowKind::Logs, None),
            WindowKind::Midi => (StoredWindowKind::Midi, None),
            WindowKind::MidiMonitor => (StoredWindowKind::MidiMonitor, None),
            WindowKind::Controllers => (StoredWindowKind::Controllers, None),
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
                    RulesFilter::Link(id) => {
                        link = Some(id.to_string());
                        StoredWindowKind::Rules
                    }
                    // Its own stored kind rather than a sentinel in `port`,
                    // because a `port` this build could not parse falls back to
                    // showing *everything* — so a spelling like "control" would
                    // silently widen the window on any build that did not know
                    // it, which is a worse answer than losing the row.
                    RulesFilter::Control => StoredWindowKind::RulesControl,
                };

                (kind, None)
            }
            WindowKind::Graph(graph) => {
                port = (!graph.port.is_empty()).then(|| graph.port.to_string());

                match graph.direction {
                    Direction::Input => (StoredWindowKind::GraphInputs, None),
                    Direction::Output => (StoredWindowKind::GraphOutputs, None),
                }
            }
            WindowKind::Routing(routing) => {
                // A window showing the whole matrix is narrowed to nothing, and
                // `"filter":{}` is that said at length: the field is skipped
                // when it is `None`, so a filter with nothing in it has to
                // *become* `None` rather than an empty object the skip cannot
                // see. `into_window` already reads an absent filter as the whole
                // matrix, which is what makes the two halves agree.
                let stored = StoredFilter::from_filter(routing);
                filter = (!is_default(&stored)).then_some(stored);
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
            link,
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
            selected: ui.selected.map(|plugin| plugin.to_string()),
            section: ui.section.map(StoredSection::from_section),
            toggled: ui.toggled.iter().map(|id| id.get()).collect(),
            settings_tab: ui.settings_tab,
            config_target: ui.config_target.map(StoredConfigTarget::from_target),
            session_target: ui.session_target.map(|id| id.to_string()),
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
            // No fallback, unlike a mixer: there is no first surface, because a
            // surface is something somebody makes rather than something livemix
            // ships. A window naming none is a window with nowhere to be put.
            StoredWindowKind::Surface => {
                WindowKind::Surface(self.view.as_deref().and_then(|id| id.parse().ok())?)
            }
            StoredWindowKind::Rta => WindowKind::Rta,
            StoredWindowKind::Tracks => WindowKind::Tracks,
            StoredWindowKind::Settings => WindowKind::Settings,
            StoredWindowKind::Config => WindowKind::Config,
            StoredWindowKind::Dsp => WindowKind::Dsp,
            StoredWindowKind::Session => WindowKind::Session,
            StoredWindowKind::Inspector => WindowKind::Inspector,
            StoredWindowKind::Logs => WindowKind::Logs,
            StoredWindowKind::Midi => WindowKind::Midi,
            StoredWindowKind::MidiMonitor => WindowKind::MidiMonitor,
            StoredWindowKind::Controllers => WindowKind::Controllers,
            // A row with no aim in it is the machine's own settings, which is
            // where this window started and where it opens from the windows
            // menu.
            StoredWindowKind::Raw => WindowKind::Raw(self.raw.unwrap_or(api::RawTarget::Global)),
            // The rule first, since it is the narrower of the two and a row
            // carrying both was written by a build that thought so as well. An
            // identifier that no longer parses leaves the window showing
            // everything rather than failing the load; see `StoredFilter`.
            StoredWindowKind::RulesControl => WindowKind::Rules(RulesFilter::Control),
            StoredWindowKind::Rules => WindowKind::Rules(
                match self.link.and_then(|id| id.parse::<GraphLinkId>().ok()) {
                    Some(link) => RulesFilter::Link(link),
                    None => RulesFilter::port(
                        self.port.and_then(|id| id.parse().ok()).unwrap_or_default(),
                    ),
                },
            ),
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
                    // A region that will not parse is a window in a box of its
                    // own, which is what every window is anyway: the same
                    // reading every other unparseable identifier here gets.
                    region: self.region.and_then(|region| region.parse().ok()),
                    maximized: self.maximized,
                    x: finite_or(self.x, default.x),
                    y: finite_or(self.y, default.y),
                    width: finite_or(self.width, default.width),
                    height: finite_or(self.height, default.height),
                    sized: self.sized,
                    // A share outside the dock is one no divider could have been
                    // dragged to, and a stack given all of a side would leave the
                    // ones under it no room to be dragged back out of.
                    share: self
                        .share
                        .filter(|share| share.is_finite())
                        .map(|share| share.clamp(MIN_STACK_PERCENT, 100.0 - MIN_STACK_PERCENT)),
                    dock_order: self.dock_order,
                    z: self.z,
                    arranged: self.arranged,
                    // An identifier that no longer parses is dropped rather than
                    // failing the load; see `StoredFilter::into_filter`. A
                    // selection naming an effect that has since been removed is
                    // no worse: the panel simply opens with nothing chosen.
                    selected: self.selected.and_then(|plugin| plugin.parse().ok()),
                    section: self.section.map(StoredSection::into_section),
                    toggled: self.toggled.into_iter().map(GlobalId::new).collect(),
                    settings_tab: self.settings_tab,
                    // Deliberately not stored; see `WinUi::settings_device`. A
                    // window read back from a layout comes up on the audio page
                    // with nothing picked, which is where that page starts
                    // anyway.
                    settings_device: None,
                    config_target: self.config_target.and_then(StoredConfigTarget::into_target),
                    session_target: self.session_target.and_then(|id| id.parse().ok()),
                    routing_kinds: self.routing_kinds,
                    routing_open: self.routing_open,
                    dsp_view: self.dsp_view,
                    rta_attack: self.rta_attack,
                    rta_release: self.rta_release,
                    rta_hidden: self.rta_hidden,
                    rta_view: self.rta_view,
                    rta_split: self.rta_split,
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

impl DecodedLayout {
    /// The surface as it ships, for a machine that is what it is.
    ///
    /// **A satellite gets a different one**, and it is the whole of what that
    /// setting changes on screen: a machine whose job is to carry what is
    /// plugged into it has no mix of its own to make, so what it opens with is
    /// the wiring — the two patchbay windows, which are where a port is joined
    /// to something out in the graph or on another machine.
    ///
    /// Nothing is *taken away*: the toolbar still opens a mixer, because a
    /// satellite is the ordinary server pointed at the link rather than a build
    /// with things missing. What changes is what somebody opening it is shown
    /// first, which is the question the setting is actually about.
    fn shipped(satellite: bool) -> Self {
        // A window like any other and can be closed; the toolbar is where
        // another comes from.
        let windows = match satellite {
            false => HashMap::from([(
                api::WindowId::new(1),
                Window::opened(WindowKind::Mix(FIRST_VIEW)),
            )]),
            true => HashMap::from([
                (
                    api::WindowId::new(1),
                    Window::opened(WindowKind::Graph(GraphFilter::side(Direction::Input))),
                ),
                (
                    api::WindowId::new(2),
                    Window::opened(WindowKind::Graph(GraphFilter::side(Direction::Output))),
                ),
            ]),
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

/// What a drag was taken hold of by, which is what the window hangs from while
/// it is being dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DragFrom {
    /// The window's own titlebar, so the pointer keeps its place in the window.
    Titlebar,
    /// A tab in the centre's row. The window a tab names is usually *not* the
    /// one showing, so there is no panel of its own to take an offset from; and
    /// the tab is what was taken hold of, so it is what the window follows from.
    Tab,
}

/// An in-progress titlebar drag.
#[derive(Debug, Clone, Copy)]
struct Drag {
    id: api::WindowId,
    /// What the window is being held by, which is what says how much of the box
    /// the gesture has hold of: a titlebar carries the box and everything taking
    /// turns in it, a tab carries one window out of it.
    from: DragFrom,
    /// Pointer offset from the window's top-left when the drag began, so the
    /// window tracks the cursor without jumping.
    dx: f64,
    dy: f64,
    /// Pointer-down position, used to distinguish a click from a drag.
    start_x: f64,
    start_y: f64,
    /// Where the pointer is now.
    ///
    /// **A drag of a docked window moves nothing until it is dropped**, so this
    /// is the only record of where it has been carried to: the box stays in its
    /// dock at its own share for the whole gesture, and the drop is placed from
    /// here. Undocking as the pointer moved is what made a sidebar reflow the
    /// instant a window was picked up: every box left in it grew to take the
    /// room, which moved the very gap the drag was being aimed at, under a
    /// gesture that had not finished.
    x: f64,
    y: f64,
    /// The window was in a dock when the drag began, so a drop that lands on
    /// nothing is what takes it out of one.
    undock: bool,
    /// Whether this has become a drag rather than a press being held. What is
    /// shown *for* a drag (the ghost on the pointer, the box it came out of
    /// dimmed, a mark where it would land) must not flash on every click of a
    /// titlebar or a tab, and a press that never moves is a click.
    moved: bool,
}

/// A measured box, kept rather than asked for again.
#[derive(Debug, Clone, Copy)]
struct DragRect {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl DragRect {
    /// `None` for an element that is not on screen: a `NodeRef` outlives the
    /// element it was set on, and a node taken out of the document measures
    /// zero.
    fn of(node: &NodeRef) -> Option<Self> {
        let rect = node.cast::<HtmlElement>()?.get_bounding_client_rect();

        (rect.width() > 0.0 && rect.height() > 0.0).then_some(Self {
            left: rect.left(),
            top: rect.top(),
            right: rect.right(),
            bottom: rect.bottom(),
        })
    }

    fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }

    fn width(&self) -> f64 {
        self.right - self.left
    }

    fn mid_x(&self) -> f64 {
        self.left + self.width() / 2.0
    }

    fn mid_y(&self) -> f64 {
        self.top + (self.bottom - self.top) / 2.0
    }
}

/// The workspace as it stood when a drag began, and what every question the
/// drag asks of the screen is answered from.
///
/// **A preview must never be what a drop is measured against.** A drag moves
/// nothing until it is dropped, so the only thing on screen that moves while
/// one is in progress is the preview drawn for it — and the preview takes room
/// now, which means a region standing above a box slides that box's titlebar
/// down. Measured live, that titlebar arrives under a pointer that was aiming
/// at the body below it, the offer turns from a stack into a tab, the region
/// goes away, the titlebar goes back up, and the two answers displace each
/// other for as long as the hand is held still.
///
/// So it is measured once. Nothing else about the workspace moves during a
/// drag, which is what makes one measurement enough; a box that was not there
/// when the gesture began has no entry and answers nothing, which is also the
/// honest answer for something that appeared under a hand already on its way
/// somewhere.
#[derive(Debug, Clone)]
struct DragLayout {
    /// The workspace row, which every dock band is measured in from.
    row: DragRect,
    /// What each box answers a titlebar drop over: its tab strip where it has
    /// one, and otherwise the titlebar of whatever is showing in it.
    hit: HashMap<Group, DragRect>,
    /// Where each box's middle is down its column, which is what says whether a
    /// drop lands above it or below it.
    boxes: HashMap<Group, f64>,
    /// Where each tab's middle is across its row.
    tabs: HashMap<api::WindowId, f64>,
}

/// What one row of the window menu acts on.
///
/// Carried so a row can be given the message it sends as a plain `fn` pointer: a
/// `Msg` handed in whole would have to be cloned out of a callback that may be
/// pressed more than once, and `Msg` carries browser events that have no
/// business being duplicated.
#[derive(Debug, Clone, Copy)]
struct Aim {
    id: api::WindowId,
    kind: WindowKind,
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

/// An in-progress drag of the divider between two stacks of a side dock.
#[derive(Debug, Clone, Copy)]
struct StackResize {
    side: DockSide,
    /// The stack above the divider. What it and the one below it hold between
    /// them is what the drag divides, and nothing else in the column moves.
    index: usize,
    start_y: f64,
    /// The shares those two had when the drag began, so the whole gesture is
    /// measured against one pair of numbers rather than accumulating.
    start_shares: (f64, f64),
}

/// What a drag in progress is being offered.
///
/// The first two are genuinely different edits rather than one with a flag:
/// joining a box leaves the arrangement of the dock alone and adds a turn to
/// something already in it, where standing a stack up divides the side. Saying
/// so here is what lets the drop apply one of them and the preview draw the
/// other without either having to work out which it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DockTarget {
    /// Join a box as a tab, landing at `index` along its tabs. The box says
    /// where it is, so this carries no side.
    Tab { group: Group, index: usize },
    /// Stand up a box of its own, at `index` among the stacks of `side`.
    Stack { side: DockSide, index: usize },
    /// The window is already exactly where this drop would put it.
    ///
    /// **Not the same answer as no target at all**, which is what takes a
    /// window *out* of its dock: a drag let go over the middle of the workspace
    /// floats the window, so a lone centre window aimed back at the centre band
    /// it is already filling would be popped out by a gesture that asked for
    /// nothing to change. Nothing is drawn for it and the drop does nothing.
    Stay,
}

impl DockTarget {
    /// Which dock this drop would put the window in, when that is a dock at all.
    ///
    /// A box being joined may be floating, and a floating box is in no dock,
    /// which is exactly what the callers asking this need to know, since what
    /// they do with the answer is light a dock up.
    fn side(self, manager: &WindowManager) -> Option<DockSide> {
        match self {
            DockTarget::Stay => None,
            DockTarget::Stack { side, .. } => Some(side),
            DockTarget::Tab { group, .. } => {
                let id = manager.group_members(group).first().copied()?;
                let ui = manager.ui(id);
                (!ui.floating).then_some(ui.dock)
            }
        }
    }
}

const MIN_FLOATING_WIDTH: f64 = 352.0;
const MIN_FLOATING_HEIGHT: f64 = 192.0;
const MIN_DOCK_WIDTH: f64 = 320.0;
const MIN_MAIN_WIDTH: f64 = 240.0;
const DRAG_THRESHOLD: f64 = 3.0;

/// `MouseEvent::button` for the middle button, which closes a tab.
const MIDDLE_BUTTON: i16 = 1;

/// And for the right one, which opens the window's menu.
///
/// Named here because what the press handlers do with it is *nothing*: a drag
/// started by it would put the catcher over the viewport, and the `contextmenu`
/// that follows the press a moment later would land on that instead of on the
/// bar it was aimed at. `prevent_default` is deliberately not called on it —
/// on this platform the browser's menu is the default action of the press
/// itself, and suppressing it here would suppress the event the menu is made
/// of.
const SECONDARY_BUTTON: i16 = 2;

/// The share of the viewport a side dock has before anyone drags it. An
/// explicit share from the outset rather than a dock sized by what it holds:
/// content sizing means opening a second panel moves the first one's edge, and
/// the surface beside it, for no reason the person opening it asked for.
const DEFAULT_DOCK_PERCENT: f64 = 20.0;

/// How far in from its edge the centre offers itself as a drop, and the floor
/// under a side dock's own strip. See [`DockSide::contains_pointer`].
const DOCK_EDGE: f64 = 36.0;

/// The least of a side dock one stack can be dragged down to.
///
/// A percentage, because that is what a stack's share is: the stacks divide the
/// side between them, and what a divider moves is where two of them meet rather
/// than how many pixels either has. Enough to leave a titlebar and the top of
/// what is under it: a stack squeezed past this is one that can no longer be
/// read, and the divider that would give it its room back is the one thing left
/// to grab.
const MIN_STACK_PERCENT: f64 = 8.0;

/// How far in from its edge a side dock that is holding nothing offers itself.
///
/// A dock is aimed at over the whole strip it occupies, which is right for one
/// that is on screen and wrong for one that is not: an empty dock occupies
/// nothing, and letting it go on claiming its stored share means a fifth of the
/// viewport that a centre window cannot be dragged across, reserved for a panel
/// that is not there. Its own edge is enough to aim at, and narrow enough that
/// the rest of the screen is free: a window is put *back* into an empty dock
/// deliberately, where crossing the middle of the screen is done constantly.
const EMPTY_DOCK_EDGE: f64 = 48.0;

/// The most of the viewport a window is given the first time it is popped out.
///
/// The size a window asks for is floored by the box the dock was giving it,
/// which is a real measurement of what its content is working with; but a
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

    // **A floor that forbids the width the dock ships at is a floor that is
    // wrong.** `MIN_DOCK_WIDTH` is a number of pixels and the default is a share
    // of the screen, and below about 1600px the pixels are the larger of the
    // two — so on an ordinary laptop the first *click* on the seam widened the
    // dock by a twentieth of the screen without being dragged anywhere, which
    // also moved the handle out from under the second press of a double-click.
    let minimum = (MIN_DOCK_WIDTH / width * 100.0)
        .min(maximum)
        .min(DEFAULT_DOCK_PERCENT);

    // The left dock's handle is on its right edge and the right dock's on its
    // left, so the same drag grows one and shrinks the other.
    let moved = match side {
        DockSide::Left => dx,
        DockSide::Center | DockSide::Right => -dx,
    };

    (start_percent + moved / width * 100.0).clamp(minimum, maximum)
}

/// How a side dock is divided between the stacks in it, as percentages in the
/// order they are drawn.
///
/// Equal shares is the answer until a divider is dragged, which is the whole of
/// the rule: a stack fills the side, two stacks take half each, and what a
/// divider moves is where two of them meet. A stack that has been given a share
/// keeps it and the ones that have not divide what is left, so dragging one
/// divider does not silently resize a stack at the other end of the column.
///
/// Always sums to 100 for a side that holds anything: shares are what the
/// browser is handed to lay the column out with, and a column that adds up to
/// less leaves a gap at the bottom which is not a stack and cannot be dropped
/// into.
fn stack_shares(shares: &[Option<f64>]) -> Vec<f64> {
    if shares.is_empty() {
        return Vec::new();
    }

    let held = shares.iter().flatten().sum::<f64>();
    let free = shares.iter().filter(|share| share.is_none()).count();
    // What the stacks with no share of their own have between them. Clamped at
    // zero: explicit shares are each bounded, but a column read back from a
    // narrower screen can still hold more of them than there is room for.
    let each = if free > 0 {
        ((100.0 - held) / free as f64).max(MIN_STACK_PERCENT)
    } else {
        0.0
    };

    let resolved = shares
        .iter()
        .map(|share| share.unwrap_or(each))
        .collect::<Vec<_>>();

    // Normalized rather than trusted. Every share here has been clamped on its
    // own, and clamped numbers do not add up to anything in particular.
    let total = resolved.iter().sum::<f64>();

    if total <= 0.0 {
        return vec![100.0 / resolved.len() as f64; resolved.len()];
    }

    resolved
        .into_iter()
        .map(|share| share / total * 100.0)
        .collect()
}

/// Where the divider between the stack at `index` and the one after it lands
/// after being dragged by `dy`, as the pair of shares those two stacks take.
///
/// Only the two: a divider is the seam between one stack and its neighbour, and
/// what it takes from one it gives to the other. Every other stack in the column
/// is untouched, which is what makes dragging the bottom divider of a tall column
/// something you can predict before you do it.
fn resized_stack(shares: &[f64], index: usize, dy: f64, height: f64) -> Option<(f64, f64)> {
    let (above, below) = (*shares.get(index)?, *shares.get(index + 1)?);
    let pair = above + below;
    let moved = dy / height.max(1.0) * 100.0;

    // The pair may be tighter than two minimums between them, on a screen too
    // short to hold what was stored. Then the seam simply does not move, rather
    // than the clamp inverting and swapping the two stacks over.
    let low = MIN_STACK_PERCENT.min(pair / 2.0);
    let high = (pair - low).max(low);
    let above = (above + moved).clamp(low, high);

    Some((above, pair - above))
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
    // never capped: it is the answer, and the window keeps it.
    if !ui.sized {
        ui.width = hint.0.min(viewport.0 * FIRST_FLOAT_SHARE);
        ui.height = hint.1.min(viewport.1 * FIRST_FLOAT_SHARE);
    }

    ui.floating = true;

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
fn decode_layout(value: &api::Value) -> bool {
    value
        .decode::<StoredLayout>()
        .is_some_and(|layout| layout.version == LAYOUT_VERSION)
}

fn encode_layout() -> Option<api::Value> {
    api::value_of(&StoredLayout {
        version: LAYOUT_VERSION,
    })
}

/// One side dock's share of the viewport, as its own row.
///
/// A bare number rather than an envelope around one. It is a single value with
/// no shape to version: what could change about it is the *meaning* of the
/// number, and that already discards the whole arrangement through
/// [`LAYOUT_VERSION`], which is what happened when it stopped being a pixel
/// count. The `config` tables check `json_valid`, and a number is valid JSON.
fn encode_dock(percent: f64) -> Option<api::Value> {
    api::value_of(&finite_or(percent, DEFAULT_DOCK_PERCENT))
}

fn decode_dock(side: DockSide, value: &api::Value) -> Option<f64> {
    let percent = value.decode::<f64>()?;
    let percent = finite_or(percent, DEFAULT_DOCK_PERCENT);
    Some(resized_dock(side, percent, 0.0, viewport_size().0))
}

/// One window's row.
fn encode_window(window: &Window) -> Option<api::Value> {
    api::value_of(&StoredWindow::from_window(window))
}

fn decode_window(value: &api::Value) -> Option<Window> {
    value.decode::<StoredWindow>()?.into_window()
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
/// Random rather than one past the highest; see [`crate::ui::random_u64`] for
/// why, which is the same reason a mixer's identifier is drawn the same way.
///
/// The empty identifier is never handed out, so `0x0` can go on meaning
/// "nothing" here as it does everywhere else. A collision with a window that
/// already exists is drawn again: at 64 bits it will not happen, and the loop
/// is cheaper than reasoning about what would happen if it did.
fn new_window_id(windows: &Windows) -> api::WindowId {
    loop {
        let id = api::WindowId::new(crate::ui::random_u64());

        if !id.is_empty() && !windows.contains_key(&id) {
            return id;
        }
    }
}

/// An identifier for a tab group that does not exist yet, drawn like a window's
/// and refused for the same two reasons; see [`new_window_id`].
fn new_region_id(windows: &Windows) -> api::RegionId {
    loop {
        let id = api::RegionId::new(crate::ui::random_u64());

        let taken = windows.values().any(|window| window.ui.region == Some(id));

        if !id.is_empty() && !taken {
            return id;
        }
    }
}

/// One box of the workspace, whether it holds one window or several.
///
/// A window that shares no box with anything is still a box, which is what
/// [`Group::Alone`] says: the alternative was every caller asking "does this
/// have a region?" and then answering the same question twice. What a drop is
/// aimed at, what fills a stack and what a tab strip is drawn for are all this,
/// so there is one thing to compare rather than an `Option` and an id beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Group {
    /// A window in a box of its own.
    Alone(api::WindowId),
    /// One of several taking turns in one box.
    Tabbed(api::RegionId),
}

impl Group {
    /// The box this window is in.
    fn of(id: api::WindowId, ui: &WinUi) -> Self {
        match ui.region {
            Some(region) => Group::Tabbed(region),
            None => Group::Alone(id),
        }
    }

    /// What a window joining this box is given, which is a region either way: a
    /// box that was one window becomes a region of two, and that is the only
    /// moment a region is ever made.
    fn region(self, windows: &Windows) -> api::RegionId {
        match self {
            Group::Tabbed(region) => region,
            Group::Alone(_) => new_region_id(windows),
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

/// Put the stack `id` is in at `index` in `side` and compact the order of every
/// window represented in that dock. `stacks` must contain the other stacks of
/// that dock, each as its windows in tab order, in their current order.
///
/// **One number does both jobs.** `dock_order` runs across the whole dock, so a
/// side holding a pair of tabs above a single window numbers them 0, 1, 2; the
/// stacks are then ordered by the first number in each and the tabs within a
/// stack by their own, and there is no second field to keep in step with the
/// first. Renumbering the whole dock on every move is what keeps that true.
fn order_in_dock(
    windows: &mut Windows,
    side: DockSide,
    mut stacks: Vec<Vec<api::WindowId>>,
    carried: &[api::WindowId],
    index: usize,
) {
    // Out of whatever stack it was in, wherever that was: a window is in one box
    // at a time, and the caller has just said which.
    for stack in &mut stacks {
        stack.retain(|window_id| !carried.contains(window_id));
    }

    stacks.retain(|stack| !stack.is_empty());

    let index = index.min(stacks.len());
    stacks.insert(index, carried.to_vec());

    for (dock_order, window_id) in stacks.into_iter().flatten().enumerate() {
        let Some(window) = windows.get_mut(&window_id) else {
            continue;
        };

        window.ui.dock = side;
        window.ui.dock_order = dock_order as u32;
    }
}

/// The same renumbering, for a window joining a stack that is already there
/// rather than standing up one of its own.
///
/// `index` is a place among that stack's tabs. Everything else about where the
/// box is (which dock, which stack of it, what share of it) is the stack's,
/// and the caller has already copied it onto the window being put in.
fn order_in_stack(
    windows: &mut Windows,
    side: DockSide,
    mut stacks: Vec<Vec<api::WindowId>>,
    id: api::WindowId,
    stack: usize,
    index: usize,
) {
    for stack in &mut stacks {
        stack.retain(|window_id| *window_id != id);
    }

    // Emptied by the window leaving it, which is a stack that is no longer
    // there: a hole in the column is a place nothing can be dropped into and a
    // divider with nothing on one side of it.
    let removed = stacks
        .iter()
        .take(stack)
        .filter(|stack| stack.is_empty())
        .count();

    stacks.retain(|stack| !stack.is_empty());

    let Some(target) = stacks.get_mut(stack.saturating_sub(removed)) else {
        // The stack it was going into held nothing but this window. It is
        // already where it was asked to be.
        return;
    };

    let index = index.min(target.len());
    target.insert(index, id);

    for (dock_order, window_id) in stacks.into_iter().flatten().enumerate() {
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

/// Dock `carried` as a stack of its own at `index` in `side`.
///
/// A stack of its own, always: this is the drop that lands *between* stacks, and
/// joining one is [`order_in_stack`].
///
/// **`carried` is a box, which is usually one window and sometimes all of one.**
/// A tab dropped here is one window and leaves whatever region it was part of,
/// which is what makes dragging a tab out into the column below it the way a
/// group is taken apart; a whole box dropped here arrives whole, and the region
/// its windows already share is what keeps them together.
fn dock_window_at(
    windows: &mut Windows,
    side: DockSide,
    stacks: Vec<Vec<api::WindowId>>,
    carried: &[api::WindowId],
    index: usize,
) {
    order_in_dock(windows, side, stacks, carried, index);

    let alone = carried.len() == 1;

    for &id in carried {
        let Some(window) = windows.get_mut(&id) else {
            continue;
        };

        window.ui.floating = false;
        // **A window carried somewhere is a window restored**, which is what a
        // titlebar drag means on every desktop. Left maximized it would be
        // drawn over the whole workspace wherever it was dropped, so the drag
        // that just aimed it at a dock would appear to have done nothing at
        // all. Joining a box is the exception and is not this function's: a
        // maximized box is where the window is going, and it takes that from
        // the box like everything else about where the box is.
        window.ui.maximized = false;

        if alone {
            window.ui.region = None;
        }

        // Whatever share the stack it was in had is that stack's, not this
        // window's: standing up a new one is asking for a share of the side
        // like every other stack that has never been dragged.
        window.ui.share = None;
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
    SetSurfaceView(SurfaceView),
    /// Unlock or lock one control surface, from the pencil in its titlebar.
    SetSurfaceEditing(SurfaceId, bool),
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
    /// of their default.
    SetToggled(api::WindowId, Rc<BTreeSet<GlobalId>>),
    /// Draw more or less of the graph in one routing window.
    SetRoutingKinds(api::WindowId, RoutingKinds),
    /// Remember what one routing window has opened out: which strips are routed
    /// a channel at a time, and which are showing their effects.
    SetRoutingOpen(api::WindowId, Rc<BTreeSet<Opened>>),
    /// Replace one window with another, in its place. See [`Press::Retarget`].
    Retarget(WindowKind, WindowKind),
    /// Any press this manager makes on a window, forwarded as-is.
    Press(WindowKind, Press),
    /// Open or dismiss the confirmation for deleting what the edit window is
    /// aimed at.
    ArmRemove(bool),
    /// Delete what the edit window is aimed at, having been asked twice.
    RemoveTarget,
    /// A press that was handled by being ignored: a middle click on a tab,
    /// which must not become a drag.
    Nothing,
    /// Toggle a window between docked and floating.
    ///
    /// These name a window that is on screen, so they carry its identifier. Only
    /// a press arriving from *outside* names a window by what it shows, since
    /// nothing out there knows which window that is; resolving one to the other
    /// is [`WindowManager::find_or_create`].
    ToggleFloat(api::WindowId),
    /// Put a window back where it opens: the dock it belongs to, as a tab of
    /// whatever is at the top of it. See [`WindowManager::misplaced`], which is
    /// what says whether there is anything to put back.
    RestoreLayout(api::WindowId),
    /// Put a window above the other floating windows.
    Focus(api::WindowId),
    /// Fill the workspace with one window, or put it back where it was.
    ToggleMaximize(api::WindowId),
    /// Persist the main analyzer's rising-bar speed.
    SetRtaAttack(Attack),
    /// Persist the main analyzer's falling-bar speed.
    SetRtaRelease(Release),
    /// Take one analyzer source out of the drawing, or put it back.
    FilterRtaSource(SampleTarget),
    /// Persist which readings of the analyzer's data are showing.
    SetRtaView(RtaView),
    /// Persist where the seam between those two readings was let go.
    SetRtaSplit(Option<f64>),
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
    /// Put this dock back to the share of the viewport it ships with.
    ///
    /// A divider dragged to an extreme is the one thing on the workspace with
    /// no way back short of dragging it out again, past a dock that is by then
    /// a few pixels wide. Evening it up on a second press is what every editor
    /// with a rail does about that.
    EvenDock(DockSide),
    /// Begin dragging the divider below the stack at this position in a side
    /// dock.
    StackResizeStart(DockSide, usize, MouseEvent),
    /// Give the two stacks either side of that divider their shares back.
    EvenStacks(DockSide, usize),
    /// Update the two shares either side of that divider.
    StackResizeMove(MouseEvent),
    /// Finish dividing the dock and persist what it settled on.
    StackResizeEnd,
    /// Put the window menu up over one window, where the pointer is.
    ///
    /// Every desktop answers a right-click on a titlebar with the window's own
    /// menu, and every row of tabs answers one on a tab: the presses here are
    /// the ones already on the bar, plus the one a row of tabs adds.
    ShowWindowMenu(api::WindowId, MouseEvent),
    /// Take that menu down.
    HideWindowMenu,
    /// Close every window taking turns in this one's box but this one.
    CloseOthers(api::WindowId),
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
    /// How every analyzer is read, as stored. Passed through for the settings
    /// window like the meters above; what the *plots* read is the context, not
    /// this.
    pub(crate) analyzer: AnalyzerConfig,
    pub(crate) graph: api::GraphConfig,
    pub(crate) solo: api::SoloConfig,
    /// Where livemix is asked to listen, as stored. Passed through like the
    /// three above: this component draws none of it, the settings window does.
    pub(crate) server: api::ServerConfig,
    /// Where recordings are written, as stored. Passed through like the rest.
    pub(crate) tracks: api::TracksConfig,
    /// Which desk this browser is reading, as stored. Passed through like the
    /// rest: the stylesheet is what draws it.
    pub(crate) theme: ThemeConfig,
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
    /// An effect's window — and a routing window narrowed to one — is titled
    /// after the plugin, so the titles follow the chains: without this a window
    /// restored before the chains were announced kept saying the effect was
    /// gone after it had arrived.
    _plugins: Listener<Change<api::ChainHost>>,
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
    /// Consulted for the same two things `view` is: what a surface is called in
    /// its titlebar, and what closing one has to take away with it.
    surfaces: SurfaceView,
    _surfaces_handle: ContextHandle<SurfaceView>,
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
    /// Each box's tabs, used to measure where across the row a drop lands.
    tab_refs: RefCell<HashMap<api::WindowId, NodeRef>>,
    /// Each window's titlebar, which is what says a drop is offering to make a
    /// tab group of the box under it.
    title_refs: RefCell<HashMap<api::WindowId, NodeRef>>,
    /// Callbacks handed down to window bodies, made once and reused.
    ///
    /// A `Callback` compares by pointer identity, so one built fresh in `view`
    /// is a prop that never equals its predecessor, and a child whose props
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
    /// The same again, for what a matrix window has opened out. Keyed by
    /// window, since there is a routing window per part of the graph anybody has
    /// asked about — and a links window per side beside them — and each is
    /// unfolded as far as its own hand has taken it.
    window_routing_open: RefCell<HashMap<api::WindowId, Callback<Rc<BTreeSet<Opened>>>>>,
    /// The name each window is drawn under, made once per window.
    ///
    /// [`WindowKind::key`] spells out what a window is showing, filter and all,
    /// and every window in the workspace was doing that again on every render of
    /// the workspace: what it answers moves only when the window is retargeted,
    /// which is when this is asked afresh.
    window_keys: RefCell<HashMap<WindowKind, AttrValue>>,
    on_rta_attack: Callback<Attack>,
    on_rta_release: Callback<Release>,
    on_rta_filter: Callback<SampleTarget>,
    on_rta_view: Callback<RtaView>,
    on_rta_split: Callback<Option<f64>>,
    on_dsp_view: Callback<DspView>,
    on_settings_tab: Callback<SettingsTab>,
    on_reset_layout: Callback<()>,
    /// The workspace row, which is what a title drag is hit-tested against. The
    /// docks themselves are not: an empty one is not on screen, and it still has
    /// to be possible to aim at.
    row_ref: NodeRef,
    /// Each side dock's share of the viewport, indexed by
    /// [`DockSide::width_index`].
    dock_widths: [f64; 2],
    /// Last layout payload loaded or sent, to avoid replaying our own update.
    layout_payload: Option<api::Value>,
    /// The payload last written or read for each window's row, so a report of
    /// our own write can be told from somebody else's and dropped.
    ///
    /// The same job the layout payload did for the whole arrangement, per
    /// window: a change is never reported back to the client that made it, but
    /// the *rows* are re-sent wholesale on a join, so a browser mid-drag has to
    /// be able to recognise its own.
    stored: RefCell<HashMap<api::WindowId, api::Value>>,
    /// Windows whose row has moved and has yet to be written. A drop renumbers
    /// a whole dock, so one gesture can move several rows.
    dirty: RefCell<BTreeSet<api::WindowId>>,
    /// The current titlebar drag, if any.
    drag: Option<Drag>,
    /// The workspace as it stood when that drag began; see [`DragLayout`].
    drag_layout: Option<DragLayout>,
    /// The window a right-click put a menu up over, and where the pointer was.
    ///
    /// **The window, not the box**: a right-click on a tab is about the window
    /// that tab names, which is usually not the one showing.
    window_menu: Option<(api::WindowId, (f64, f64))>,
    /// What the current drag is being offered, if anything.
    dock_target: Option<DockTarget>,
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
    /// The current drag of a divider between two stacks, if any.
    stack_resize: Option<StackResize>,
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

    /// Put a window's placement back, having worked on a copy of it, and carry
    /// *where it is* across to whatever shares its box.
    ///
    /// Only where it is. What a window shows and what it is aimed at are its
    /// own, tab or not: two windows in one box are still two windows, and
    /// copying the settings page across to the analyzer beside it would be a
    /// group that is one window wearing several names.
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
    ///
    /// **This is where every "there is one of that window" rule now lives.**
    /// Identity used to say it: a map keyed by what a window showed could not
    /// hold two settings windows, so the invariant held whether or not anybody
    /// meant it. A window is a number now, so the rule has to be *kept*, by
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
    ///
    /// Where the kind is one of the ones there is only *one* window of, a record
    /// of that window showing some other part of the same thing is taken over
    /// rather than left behind. A live one has already been retargeted by the
    /// press ([`OpenWindows::show`]); this is the closed ones, which are kept so
    /// that reopening puts a window back where it was left. Without it, a rules
    /// window closed while narrowed to one rule is a row nothing will ask for
    /// again, and the next press opens a second window in the place the first
    /// one had.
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
    ///
    /// [`Self::find`] asked one step narrower, and the step is exactly the one
    /// [`WindowKind::same_window`] makes: for everything but the three windows
    /// that filter, this is the same question. What it answers is which record
    /// to take over, so that a rules window narrowed to one rule is the rules
    /// window rather than a second one opened beside it.
    ///
    /// It used to answer whether a window was *fresh* as well, and therefore
    /// whether to place it. It cannot: a record is made by anything that merely
    /// aims a window, long before anybody has decided where that window goes.
    /// That question is [`WinUi::arranged`]'s.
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

    /// One window's titlebar, which is what a drop offering to make a tab group
    /// is measured against.
    fn title_ref(&self, id: api::WindowId) -> NodeRef {
        self.title_refs.borrow_mut().entry(id).or_default().clone()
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
        // Nothing is here unconditionally. The mixer used to be, and while it
        // was, closing the last one did nothing whatsoever: the close button
        // took it out of the open set and this put it straight back. A mixer is
        // opened by a press like everything else (from the toolbar), and the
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

    /// The stacks one dock is holding, each as the windows taking turns in it in
    /// tab order, in the order they are drawn down the dock.
    ///
    /// This is the arrangement `view` draws and the arrangement a drop is
    /// resolved against, so both are asking one method rather than agreeing
    /// twice. Grouping is by [`Group`] and ordering by `dock_order` throughout;
    /// see [`order_in_dock`] for why one number does both.
    fn docked_stacks(
        &self,
        side: DockSide,
        exclude: Option<api::WindowId>,
    ) -> Vec<Vec<api::WindowId>> {
        let mut stacks: Vec<(Group, Vec<api::WindowId>)> = Vec::new();

        for (id, Window { ui, .. }) in self.present_windows() {
            // The same buckets `view` sorts them into, and it has to stay the
            // same ones: a window that is drawn somewhere else still remembers
            // the dock it belongs to, so asking only where it belongs counts a
            // maximized panel as filling a dock that is standing empty on
            // screen, which is a dock that goes on claiming its whole strip
            // against a drag aimed past it.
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

    /// The window showing in a stack, which is whichever of them was last
    /// brought forward.
    ///
    /// Nothing stores which tab is up, for the reason the centre never stored
    /// it: the one in front *is* the one showing, so pressing a tab is focusing
    /// it and there is no second fact that can come to disagree.
    fn front_of(&self, stack: &[api::WindowId]) -> Option<api::WindowId> {
        stack
            .iter()
            .max_by_key(|id| (self.ui(**id).z, **id))
            .copied()
    }

    /// How a side dock is divided between the stacks it is holding.
    ///
    /// A stack's share is carried by every window in it, so it is read off the
    /// first: they are written together, and a stack whose windows disagreed
    /// about how tall it is would be one drawn at whichever of them happened to
    /// be first.
    fn shares_in(&self, stacks: &[Vec<api::WindowId>]) -> Vec<f64> {
        let held = stacks
            .iter()
            .map(|stack| stack.first().and_then(|id| self.ui(*id).share))
            .collect::<Vec<_>>();

        stack_shares(&held)
    }

    /// The same division, with the region a drop is being previewed at standing
    /// in the column as the box it would become, at `at`.
    ///
    /// **The preview is the arrangement.** A region drawn at some height of its
    /// own is a promise about where the window lands that the drop does not
    /// keep, so it is given a share exactly the way a new stack is given one —
    /// no share of its own, dividing whatever the stacks that have been dragged
    /// to a size leave over — and what is on screen while the pointer is held
    /// is the column that appears when it is let go.
    ///
    /// The region takes real room, and that is safe: inserting it at `at` only
    /// ever moves the boxes from `at` down *away* from the pointer and pulls the
    /// ones above it *up*, and those are the two directions each of them is
    /// compared in. So the answer cannot change because of the preview drawn
    /// for it, which is the one thing that would make the column shudder
    /// between two arrangements at a boundary.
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
    ///
    /// Everything about where a box is lives on each of its windows, so this is
    /// the only way any of it is ever changed: a region is one box for exactly
    /// as long as its windows agree about where that box is, and a move applied
    /// to the tab that was dragged alone is a group that comes apart the moment
    /// it is dropped.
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
    ///
    /// Usually it is holding the box itself (a drag moves nothing until the
    /// drop, so the window is still exactly where it was), and this is then
    /// simply the same answer said a second way. The one case it is not is a
    /// *maximized* box, which is drawn over the workspace rather than in the
    /// dock it belongs to, and so is invisible to
    /// [`WindowManager::docked_stacks`].
    ///
    /// `undock` is what says the window was in a dock when the drag began: one
    /// that was already floating leaves no gap behind it, and reserving the dock
    /// it remembers would open a gap that was not there.
    fn dock_reserved(&self, side: DockSide) -> bool {
        self.drag
            .is_some_and(|drag| drag.undock && self.ui(drag.id).dock == side)
    }

    /// What the point under the pointer is offering a dragged window, if
    /// anything.
    ///
    /// Two questions in one pass, and the order between them is the whole of the
    /// gesture: **a titlebar or a tab strip is asked first**, because that is a
    /// thing on screen being aimed at, where a dock band is a region of the
    /// workspace being passed through. Every box answers a titlebar drop,
    /// floating ones included: a group is a property of a box, and a box
    /// floating in the middle of the screen is a box.
    fn dock_target_at(&self, dragged: api::WindowId, x: f64, y: f64) -> Option<DockTarget> {
        let layout = self.drag_layout.as_ref()?;

        if let Some(target) = self.tab_target_at(layout, dragged, x, y) {
            return Some(target);
        }

        let rect = layout.row;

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
            // holding a panel: a gap that can be seen and not aimed at would be
            // worse than no gap at all.
            //
            // **And one already offering the drop claims its whole strip too**,
            // which is the hysteresis the region makes necessary: the preview
            // stands in the row at the width the dock will have, so a band that
            // stayed at its edge would be a ghost you could see, could not be
            // inside of, and which collapsed the moment the pointer entered it.
            // It cannot oscillate — going in wants the edge and coming out
            // wants the whole strip, and the two never both answer.
            let near = match side.width_index() {
                Some(_)
                    if self.docked_stacks(*side, Some(dragged)).is_empty()
                        && !self.dock_reserved(*side)
                        && !self.dock_offered(*side) =>
                {
                    EMPTY_DOCK_EDGE
                }
                Some(index) => (rect.width() * self.dock_widths[index] / 100.0).max(DOCK_EDGE),
                None => DOCK_EDGE,
            };

            side.contains_pointer(&rect, x, y, near, DOCK_EDGE)
        })?;

        // In the same order as they are drawn, and without the window being
        // dragged, which is exactly what is on screen to drop between while a
        // drag is in progress.
        let stacks = self.docked_stacks(side, Some(dragged));

        // Down the stacks, each half of one targeting the gap on that side: the
        // upper half of a box stands a new one up above it and the lower half
        // below it, and a drop past the bottom one goes under the column. That
        // is what dividing a dock is.
        //
        // The same question in the centre as at the sides. The centre gives what
        // is in it the whole of the room (the mixer and the wide matrices go
        // there because they need every pixel of it), but that is what a column
        // holding one box does anyway, and a drop aimed at the half of a box was
        // answered there with a tab whichever half it was. A window opened into
        // the centre still becomes a tab of what is already there; it is only a
        // drop deliberately aimed above or below one that divides it.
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
    ///
    /// A method rather than the `Msg::Close` arm it was, because the window menu
    /// closes several at once and every one of them has to go the same way: a
    /// mixer's arrangement goes with it, the analyzer's sources are turned off,
    /// and a second answer to any of that is a window closed differently
    /// depending on which press asked.
    fn close_window(&mut self, id: WindowKind) {
        match id {
            // Closing the analyzer also stops the analysis: leaving the
            // sources on would have the backend computing spectra that
            // nothing is drawing. The panel itself goes now rather than
            // when the last of those requests comes back.
            WindowKind::Rta => {
                self.rta_open = false;
                self.close_rta();
            }
            // **A mixer given over to a strip's routes is not a mixer.** It
            // is a panel a Feeds press put up, there is one of it however
            // many strips have been looked at, and it is named after
            // whatever it is aimed at right now — so closing it is the end
            // of it, arrangement and window row alike. The row goes for the
            // reason `prune` takes any other away (a closed window nothing
            // can open again), and here rather than there because this is
            // the one window kind of which that is true the moment it is
            // closed: the next press draws a new identifier.
            WindowKind::Mix(view) if self.view.feeding(view).is_some() => {
                self.open_windows.close(id);
                self.view.remove_view(view);

                if let Some(window) = self.find(id) {
                    self.forget(window);
                }
            }
            // **Every other mixer is kept, as a surface is**, and for the
            // same reason: it is *arranged* — named, coloured, narrowed to
            // the strips one job needs — and closing the box it was drawn in
            // is not a decision to throw that away. It used to go with its
            // window, on the argument that a mixer holds nothing but a set
            // of hidden strips and a new one is a new identifier; what that
            // missed is that a set of hidden strips somebody chose is
            // exactly the thing there was nowhere to get back to. The
            // windows menu is where a closed one is opened again or unmade
            // for good, and `prune` is what takes the window row away once
            // the mixer itself has gone.
            //
            // Closed, not toggled: a close button is only ever reachable
            // on a window that is up, and asking to toggle it is asking
            // for it back if that ever stops being true.
            id => self.open_windows.close(id),
        }
    }

    /// The window's own menu, put up by a right-click on its titlebar or on a
    /// tab naming it.
    ///
    /// **The presses already on the bar, plus the one a row of tabs adds.** It
    /// is not a second place to keep window commands: every row here is a
    /// button that is already somewhere, so the menu is a way of *reaching*
    /// them — which is what makes it right for a background tab, whose window
    /// has no bar of its own on screen at all.
    fn window_menu(&self, ctx: &Context<Self>) -> Html {
        let Some((id, at)) = self.window_menu else {
            return Html::default();
        };

        let Some(kind) = self.kind(id) else {
            return Html::default();
        };

        let link = ctx.link();
        let ui = self.ui(id);

        // A press that *does* something to the box takes the menu down with it,
        // the same rule a strip's menu follows.
        let row =
            |test: &'static str, icon: &'static str, label: AttrValue, msg: fn(Aim) -> Msg| {
                let aim = Aim { id, kind };

                let onclick =
                    link.batch_callback(move |_: MouseEvent| vec![msg(aim), Msg::HideWindowMenu]);

                html! {
                    <button type="button" class="menu-option" data-test={test} {onclick}>
                        <span class={classes!("icon", icon)} aria-hidden="true" />
                        <span>{label}</span>
                    </button>
                }
            };

        let maximize = row(
            "window-menu-maximize",
            if ui.maximized {
                "arrows-pointing-in"
            } else {
                "arrows-pointing-out"
            },
            self.l10n.text(if ui.maximized {
                "window-restore"
            } else {
                "window-maximize"
            }),
            |aim| Msg::ToggleMaximize(aim.id),
        );

        let float = row(
            "window-menu-float",
            if ui.floating {
                "arrow-up-right"
            } else {
                "arrow-down-left"
            },
            self.l10n.text(if ui.floating {
                "window-dock"
            } else {
                "window-float"
            }),
            |aim| Msg::ToggleFloat(aim.id),
        );

        // Only where there is a way back to offer, exactly as the button on the
        // bar is: a window sitting where its kind puts it has nothing to put
        // back.
        let restore = self.misplaced(kind, &ui).then(|| {
            row(
                "window-menu-restore",
                "arrow-uturn-left",
                self.l10n.text("window-restore-layout"),
                |aim| Msg::RestoreLayout(aim.id),
            )
        });

        // The one row that is not a button from somewhere else, and the reason
        // a row of tabs has a menu at all: closing the five things you are not
        // looking at is otherwise five presses of a button that keeps moving.
        let others = (self.group_members(Group::of(id, &ui)).len() > 1).then(|| {
            row(
                "window-menu-close-others",
                "x-mark",
                self.l10n.text("window-close-others"),
                |aim| Msg::CloseOthers(aim.id),
            )
        });

        let close = kind.closable().then(|| {
            row(
                "window-menu-close",
                "x-mark",
                self.l10n.text("window-close"),
                |aim| Msg::Close(aim.kind),
            )
        });

        html! {
            <ContextMenu
                icon={kind.icon()}
                prompt={self.window_title(kind)}
                at={at}
                on_close={link.callback(|()| Msg::HideWindowMenu)}
            >
                <div class="menu-list">
                    {maximize}
                    {float}
                    {restore}
                </div>
                <div class="menu-list">
                    {others}
                    {close}
                </div>
            </ContextMenu>
        }
    }

    /// Measure the workspace a drag is about to be aimed around; see
    /// [`DragLayout`].
    ///
    /// Once per gesture, at the press rather than at the first move: nothing
    /// has been drawn for the drag yet, so this is the workspace as the hand
    /// found it — and a press that turns out to be a click has cost one pass of
    /// `getBoundingClientRect` over the windows on screen.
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

            // **The titlebar, and the whole of it.** Only the window in front
            // has one, which is what makes this one entry per box however many
            // windows take turns in it.
            //
            // It used to be the tab *strip* wherever a box had one, on the
            // argument that the two are the same offer and only one of them is
            // ever on screen. They are the same offer and they are no longer
            // one or the other: a strip is drawn *inside* the titlebar now,
            // where the title would have been, and it is `flex: 0 1 auto` — so
            // it covers its own tabs and nothing else, leaving the rest of the
            // bar (the space past the last tab, and the buttons at the far end)
            // answering no drop at all. What a box with two windows in it
            // offered was therefore a couple of tab-widths, and a drop anywhere
            // else along its head fell through to the dock band underneath and
            // stood a *second box* up over the one being aimed at.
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
    ///
    /// Only for a window that is a box on its own: one taking turns in a box is
    /// pulled out of it by such a drop, and one that is floating is docked by
    /// it, and neither of those is nothing happening. Removing a lone box from
    /// its column and putting it back at the place it held is the identity, and
    /// that place is the only index that is — which is what makes this one
    /// comparison rather than a rehearsal of the move.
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
    ///
    /// The dragged window's own box is not offered: a drop that puts a window
    /// back where it already is has done nothing, and it would light up the
    /// moment a drag began, before the pointer had gone anywhere.
    fn tab_target_at(
        &self,
        layout: &DragLayout,
        dragged: api::WindowId,
        x: f64,
        y: f64,
    ) -> Option<DockTarget> {
        let dragged_group = Group::of(dragged, &self.ui(dragged));

        // Except when what is being dragged is one *tab* of that box, which is
        // how a row of tabs is put in order: the drop that moves a tab to
        // another box is the same drop that moves it along the row it is in, and
        // a box that would not answer its own tab is a row that can only be
        // taken apart. A box being carried by its titlebar is still not
        // offered: that is the whole box moving, and there is nothing in it to
        // reorder.
        let reorder = self
            .drag
            .is_some_and(|drag| drag.id == dragged && drag.from == DragFrom::Tab);

        for (id, window) in self.present_windows() {
            let group = Group::of(id, &window.ui);

            if group == dragged_group && !reorder {
                continue;
            }

            // The strip, when the box has one, and otherwise the titlebar of
            // whatever is showing in it. Both are the same offer (join this
            // box), and which of them is on screen is a question about how many
            // windows the box already holds. Measured when the drag began, not
            // now; see `DragLayout`.
            let Some(hit) = layout.hit.get(&group) else {
                continue;
            };

            if !hit.contains(x, y) {
                continue;
            }

            // The box as it will be once the drop has been made, which is
            // without the window being dragged: it is still standing in the row
            // it came from (a drag moves nothing until it is dropped), and a
            // place counted with its own tab still in it is a place out by one
            // for every tab past it. See `mark` in `render_tabs`, which walks
            // this back the other way to draw it.
            let mut stack = self.group_members(group);
            stack.retain(|id| *id != dragged);

            if stack.is_empty() {
                continue;
            }

            // Across the tabs where there are tabs to read across; onto the end
            // where the box is one window, since there is one place to put a
            // second and no row to have aimed along.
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
    ///
    /// **This is the only place a region is ever made.** A box holding one
    /// window has no region (it does not need one, being told apart by the
    /// window in it), so the first window to join gives both of them a drawn
    /// identifier, and from then on the box is that identifier.
    ///
    /// Where the box is comes across in full: a window keeping its own dock or
    /// its own floating corner while naming the same region is two boxes
    /// claiming to be one, drawn wherever whichever of them is in front happens
    /// to be.
    fn join_group(&mut self, id: api::WindowId, group: Group, index: usize) {
        // Whatever else is in the box, since that is what says where the box
        // is, never the window being put into it. A tab moved along the row it
        // is
        // already in joins the box it is already in, and taking the first member
        // for the host would have such a drop measure the window against itself
        // and then refuse it for being one and the same.
        let Some(&host) = self
            .group_members(group)
            .iter()
            .find(|&&member| member != id)
        else {
            return;
        };

        let region = group.region(&self.windows);
        let placement = self.ui(host);

        // Every window of the box it was in *and* the one it is joining: the
        // first because a box that has lost a window may now be one window,
        // the second because the region is new when the box was one window.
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

        // A floating box is in no dock, so there is no column to renumber;
        // but its tabs are still ordered by the same number, so the box itself
        // is put back in order. Skipping it is a tab dropped between two others
        // that lands wherever its old number happens to fall.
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
    ///
    /// Its own default, floored by the box the dock is currently giving it: the
    /// docked box is a real measurement of what the content is working with, so
    /// a panel that has been given room in the dock keeps it, but only ever as a
    /// floor: the dock decides that width and clips that height, so it is not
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

    /// Take a window out of the box it was in and leave it floating where the
    /// drag let go of it.
    ///
    /// Dragged out rather than pressed out, so the pointer says where it goes
    /// and only the size comes from the window, which is the one thing
    /// [`Self::float_geometry`] is still asked for here.
    fn float_at(&mut self, drag: Drag, carried: &[api::WindowId]) {
        // Out of the box it was taking turns in, before anything about where it
        // is is written. Placement is carried across every window of a box, so a
        // tab that floats while still naming its region takes the rest of the box
        // into the middle of the screen with it, and a tab pulled out is
        // precisely how a group is taken apart.
        //
        // **Unless the box itself is what is being carried**, in which case the
        // region is what holds it together and taking the front window out of it
        // is the very thing a titlebar drag is not: the rest of the box follows
        // through `set_ui` below, which writes placement to every window naming
        // the same region.
        if let Some(window) = self.windows.get_mut(&drag.id) {
            if carried.len() == 1 {
                window.ui.region = None;
            }

            window.ui.share = None;
            // Carried out of the box it was in and let go, which restores it;
            // see `dock_window_at`. Maximized *and* floating is a window drawn
            // over the whole workspace, so the corner it was let go at would
            // never be seen.
            window.ui.maximized = false;
            self.dirty.borrow_mut().insert(drag.id);
        }

        let mut ui = self.float_geometry(drag.id, self.ui(drag.id));

        let (viewport_width, viewport_height) = viewport_size();
        ui.x = (drag.x - drag.dx).clamp(0.0, (viewport_width - ui.width).max(0.0));
        ui.y = (drag.y - drag.dy).clamp(0.0, (viewport_height - ui.height).max(0.0));
        self.set_ui(drag.id, ui);
    }

    /// Give a previously untouched docked window an entry of its own before
    /// another interaction (focus or minimize) makes it a persisted one.
    ///
    /// Nothing to do now: a window *is* its entry, so one that can be named
    /// already has one. Kept as the one place that says so, since the callers
    /// are asking a real question (whether this window is known), and the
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

    /// The surface this machine ships with, which is not the same on a
    /// satellite; see [`DecodedLayout::shipped`].
    ///
    /// Read when it is wanted rather than kept, because what it depends on
    /// arrives from the server and a copy would be a second thing to keep in
    /// step for a question asked twice in a session.
    fn shipped(&self) -> DecodedLayout {
        DecodedLayout::shipped(self.global.server().borrow().satellite)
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
        // depend on the order a `HashMap` happens to iterate in: the same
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
            // press cannot produce one, but two browsers pressing at the same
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
            // written (the row still says where it was when the drag started),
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
        // event moves it out again, which is what resizing a window looked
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
    /// was left. That is worth having for the windows somebody will open again
    /// (the settings, the analyzer), and is a leak for the ones named after
    /// something in the model: a plugin editor per port ever opened, a links
    /// window per port ever narrowed to. Those accumulate for the life of the
    /// session and can never be reopened, because there is nothing left to press.
    ///
    /// Only *closed* ones. A window still on screen showing something that has
    /// just been removed is closed by whoever noticed, which is a different act
    /// with a different answer; see `close_plugin_window`.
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
                // with the strip still there, and a closed window naming an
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
                // A rule can go the way a port can, and a window showing one
                // that has been deleted is a window showing nothing at all.
                WindowKind::Rules(RulesFilter::Port(port)) => ports.get(&port).is_none(),
                WindowKind::Rules(RulesFilter::Link(link)) => {
                    self.global.graph_links().borrow().get(&link).is_none()
                }
                WindowKind::Routing(filter) => {
                    filter.bus.is_some_and(|bus| buses.get(&bus).is_none())
                }
                // A surface unmade from the windows menu is one this box can
                // never show again: the identifier is gone and a new surface is
                // a new one. The window's row goes with it here rather than
                // beside the removal, because the menu has no window manager to
                // ask and this pass is already the one place a window outliving
                // its subject is noticed.
                WindowKind::Surface(surface) => !self.surfaces.exists(surface),
                // The same, for the same reason, now that a mixer outlives its
                // window too. Every mixer on screen has a stored row — a view
                // given over to routes writes one when the press makes it, and
                // `Mix::create` writes one for the mixer that ships — so a Mix
                // window naming nothing is a mixer somebody unmade, and this is
                // the one place that can take its row away.
                WindowKind::Mix(view) => !self.view.exists(view),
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
            self.forget(id);
        }

        true
    }

    /// Take one window's record away entirely: the window itself, the copy of
    /// the row this browser wrote, and the row.
    ///
    /// All three, because they are one fact said in three places: a window left
    /// in the map is one `publish_open` goes on answering for, and a row left
    /// behind is one the next join reads back.
    fn forget(&mut self, id: api::WindowId) {
        self.windows.remove(&id);
        self.stored.borrow_mut().remove(&id);
        self.global.remove_config(api::window_key(id), LAYOUT_SCOPE);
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

        let Some(payload) = encode_window(window) else {
            self.errors
                .emit(Error::new(Message::SavingLayout, "the window"));
            return;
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
        // `layout` row is what says so: a session with window rows and no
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
    /// **The kind's own answer, for every kind.** A routes mixer used to be the
    /// exception — forced into the left dock, so it read into the surface from
    /// the side the signal comes in on — and what that cost was a panel a strip
    /// wide holding a run of strips, taking its width out of the mixer it was
    /// answering about. It docks centre with every other mixer now and opens as
    /// a tab of the box the one that opened it is already in, which is where a
    /// second view of the same desk belongs: the two take turns rather than
    /// dividing the room.
    ///
    /// Nothing is left here but the delegation, and that is worth keeping as a
    /// method: `misplaced` asks it rather than the kind directly, so where a
    /// window *opens* stays one answer even when it stops being the kind's.
    fn dock_for(&self, kind: WindowKind) -> DockSide {
        kind.default_dock()
    }

    /// Whether a window has been *put* somewhere other than where it opens,
    /// which is the one thing a restore has to undo and the only reason to offer
    /// one.
    ///
    /// Asked of [`Self::dock_for`] rather than of the kind's own answer, because
    /// that is what decides where a window opens, and the two need not be the
    /// same: a window whose dock is a fact about what it is *showing* rather
    /// than about its kind has not been moved by being where it was put.
    ///
    /// Where it is, and never how big it is: a panel is resized by dragging its
    /// edge or the seam beside it, and counting that would put the button on
    /// every titlebar the moment anybody touched a divider. Being a *tab* of
    /// another box is not counted either, and for the same reason: a window
    /// opened into a dock joins the box at the top of it, so it is a tab before
    /// anybody has dragged anything.
    ///
    /// Maximizing is left out because it already has its own way back, in the
    /// button that did it. Two buttons undoing one thing is two answers to
    /// whether it has been undone.
    fn misplaced(&self, kind: WindowKind, ui: &WinUi) -> bool {
        ui.floating || ui.dock != self.dock_for(kind)
    }

    /// Put a window into a dock the way one nobody has arranged arrives there.
    ///
    /// Every dock, not only the sides: the centre is one box, so being tabbed
    /// into it is the only way of being in it at all. Which is asked of
    /// [`WinUi::arranged`] rather than of whether the window is new, and so it
    /// happens on every open until a hand decides otherwise.
    ///
    /// **A window opens as a tab of what is already there.** The dock it lands
    /// in is one column, and a window opened into a share of it is a panel that
    /// is shorter for every one opened before it: the arrangement that used to
    /// be answered by minimizing the rest, which left a column of titles and one
    /// panel. As a tab it has the whole of the box, and what was there is one
    /// press away rather than one press from being restored.
    ///
    /// The first box of the dock, since the top of a column is where the thing
    /// just asked for belongs; and only when there is one, because a dock
    /// holding nothing has no box to be a tab of.
    ///
    /// One method rather than two because "put it back where it opens" has to
    /// *be* where it opens: a restore that stood a box up beside the tabs would
    /// put the window somewhere no window has ever opened, and in the centre,
    /// which is one box, somewhere the dock does not really have.
    /// The box drawn over the whole workspace, if one is.
    ///
    /// `exclude` is the window being placed, which is not itself an answer: a
    /// window that is somehow already maximized is not a box for itself to join.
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

    /// Record that a hand has decided where this window goes, so opening it
    /// again leaves it there.
    ///
    /// One window's, never the box's: see [`WinUi::arranged`] for why this is
    /// the one placement fact [`Self::set_group_ui`] does not carry across.
    fn mark_arranged(&mut self, id: api::WindowId, arranged: bool) {
        if let Some(window) = self.windows.get_mut(&id)
            && window.ui.arranged != arranged
        {
            window.ui.arranged = arranged;
            self.dirty.borrow_mut().insert(id);
        }
    }

    /// Put a window at the front, marking every row the renumbering moved.
    ///
    /// **The only way to raise a window.** [`bring_to_front`] renumbers every
    /// `z` there is, so a raise is a change to *every* row rather than to one,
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
        let Some(payload) = encode_layout() else {
            self.errors
                .emit(Error::new(Message::SavingLayout, "the arrangement"));
            return;
        };

        if self.layout_payload.as_ref() == Some(&payload) {
            return;
        }

        self.layout_payload = Some(payload.clone());
        self.global.set_config(LAYOUT_KEY, payload, LAYOUT_SCOPE);
    }

    /// Write one side dock's share, and only that side's.
    ///
    /// Written when the drag ends, and for the side that moved and no other.
    /// Packed with the other side it restated a number nothing had touched and
    /// handed both to every other screen; alone, the write says the one thing
    /// that changed.
    fn persist_dock(&mut self, side: DockSide) {
        let (Some(field), Some(index)) = (side.field(), side.width_index()) else {
            return;
        };

        let Some(payload) = encode_dock(self.dock_widths[index]) else {
            self.errors
                .emit(Error::new(Message::SavingLayout, "the dock's share"));
            return;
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
    /// showing. Keeping the two apart is the whole change: a window used to be
    /// nothing but the second.
    /// One box of the workspace, drawn as the window showing in it.
    ///
    /// **The box is the element and the panel is what it holds.** Everything
    /// about *where* a box is (fixed and positioned while floating, a share of
    /// a column while docked, over the whole workspace while maximized) is on
    /// the outer element, so the tab strip is above the panel and outside its
    /// frame while still being carried by whatever moves the box. A strip that
    /// was a sibling of the box would have to be positioned all over again to
    /// stay against one; a strip *inside* the panel is a row of tabs drawn
    /// within the thing they name.
    ///
    /// `tabs` is that strip, naming the others taking turns in the same box,
    /// when there are others.
    ///
    /// `share` is how much of its side dock this box takes, when it is in one.
    fn render_window(
        &self,
        ctx: &Context<Self>,
        id: api::WindowId,
        window: &Window,
        tabs: Option<Html>,
        share: Option<f64>,
    ) -> Html {
        let link = ctx.link();
        let Window { kind, ui, .. } = window;
        let (kind, ui) = (*kind, ui.clone());

        let on_toggle_float = link.callback(move |_| Msg::ToggleFloat(id));
        let on_focus = link.callback(move |_: MouseEvent| Msg::Focus(id));
        let on_maximize = link.callback(move |_| Msg::ToggleMaximize(id));
        let on_restore = link.callback(move |_| Msg::RestoreLayout(id));
        let on_close = link.callback(move |_| Msg::Close(kind));
        let on_release = link.callback(|_: MouseEvent| Msg::DragEnd(true));

        // The middle button closes, on the titlebar exactly as on a tab — a box
        // holding one window draws its name in the titlebar *instead* of a tab
        // (`title` is `tabs.is_none()`), so a gesture that worked only on a tab
        // was one that stopped working the moment a box was down to one window,
        // which is the box most likely to be closed.
        let on_drag_start = link.callback(move |e: MouseEvent| {
            // A middle press is never a drag, and taking it here is also what
            // keeps the browser's own middle-press gesture (autoscroll) from
            // being armed over the surface.
            if e.button() == MIDDLE_BUTTON {
                e.prevent_default();
                return Msg::Nothing;
            }

            // The right button is the window menu's; see `SECONDARY_BUTTON`.
            if e.button() == SECONDARY_BUTTON {
                return Msg::Nothing;
            }

            // **Double-clicking a titlebar maximizes and restores**, which is
            // the one window gesture every desktop has and the only one here
            // that had no answer but the button beside it.
            //
            // Counted off the *press* rather than waited for as a `dblclick`,
            // because the press is what starts a drag: the catcher that a drag
            // puts over the viewport takes the release, so no `click` ever
            // lands on the bar and the browser never makes a `dblclick` of the
            // pair. `detail` is the count the browser has already kept.
            if e.detail() >= 2 {
                e.prevent_default();
                return Msg::ToggleMaximize(id);
            }

            Msg::DragStart(id, DragFrom::Titlebar, e)
        });

        let on_aux_close = link.batch_callback(move |e: MouseEvent| {
            (e.button() == MIDDLE_BUTTON && kind.closable()).then(|| {
                e.prevent_default();
                Msg::Close(kind)
            })
        });

        let body = match kind {
            WindowKind::Mix(view) => html! {
                <Mix
                    {view}
                    ready={ctx.props().ready}
                    onwebsocketerror={ctx.props().onwebsocketerror.clone()}
                />
            },
            WindowKind::Surface(surface) => html! {
                <Surface id={surface} disabled={!ctx.props().ready} />
            },
            WindowKind::Routing(filter) => html! {
                <Routing
                    ready={ctx.props().ready}
                    filter_from={filter.from}
                    filter_to={filter.to}
                    filter_bus={filter.bus}
                    filter_effect={filter.effect}
                    kinds={ui.routing_kinds}
                    // This window's own, not the kind's: there is a routing
                    // window per part of the graph anybody has asked about, and
                    // how much of it each is drawing is each one's answer.
                    onkinds={link.callback(move |kinds| Msg::SetRoutingKinds(id, kinds))}
                    open={Rc::new(ui.routing_open.clone())}
                    onopen={self.window_routing_open(ctx, id)}
                    onwebsocketerror={ctx.props().onwebsocketerror.clone()}
                />
            },
            WindowKind::Graph(graph) => html! {
                <GraphLinks
                    ready={ctx.props().ready}
                    direction={graph.direction}
                    filter_port={graph.port}
                    // The patchbay opens its ports out the way the routing
                    // matrix opens its runs, out of the same set on this
                    // window's own row: it is the same question about the same
                    // strip, asked in the window beside it.
                    open={Rc::new(ui.routing_open.clone())}
                    onopen={self.window_routing_open(ctx, id)}
                    onwebsocketerror={ctx.props().onwebsocketerror.clone()}
                />
            },
            WindowKind::Tracks => html! {
                <Tracks ready={ctx.props().ready} />
            },
            // Every callback below is cloned rather than made: see
            // `plugin_selects` for what building one here costs.
            WindowKind::Rta => html! {
                <Rta
                    attack={Some(ui.rta_attack)}
                    release={Some(ui.rta_release)}
                    onattack={self.on_rta_attack.clone()}
                    onrelease={self.on_rta_release.clone()}
                    hidden={ui.rta_hidden.clone()}
                    onfilter={self.on_rta_filter.clone()}
                    mode={Some(ui.rta_view)}
                    onview={self.on_rta_view.clone()}
                    split={ui.rta_split}
                    onsplit={self.on_rta_split.clone()}
                />
            },
            WindowKind::Settings => html! {
                <Settings
                    tab={ui.settings_tab}
                    device={ui.settings_device.clone()}
                    meters={ctx.props().meters}
                    analyzer={ctx.props().analyzer}
                    graph={ctx.props().graph}
                    solo={ctx.props().solo}
                    server={ctx.props().server.clone()}
                    tracks={ctx.props().tracks.clone()}
                    theme={ctx.props().theme}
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
            // model through the same context, and because what a slot is is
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
            // nothing to show (the layout puts it back before anything has
            // been pressed, and whatever it was aimed at may since have been
            // removed), so it says so rather than rendering a form over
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
            WindowKind::Logs => html! { <Logs /> },
            WindowKind::Midi => html! { <MidiMappings /> },
            WindowKind::MidiMonitor => html! { <MidiMonitor /> },
            WindowKind::Controllers => html! { <Controllers /> },
            WindowKind::Rules(rules) => html! { <Rules filter={rules} /> },
            WindowKind::Raw(target) => html! { <Raw {target} /> },
            WindowKind::Inspector => {
                let toggled = Rc::new(ui.toggled.clone());
                let ontoggle = self.window_toggled(ctx, id);

                html! {
                    <Inspector
                        aim={self.open_windows.inspecting()}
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

        // What is being carried, said by dimming what it came out of. A docked
        // box stays exactly where it is for the length of the drag, so this is
        // the only thing on it that says it has been picked up.
        let dragging = self.drag.is_some_and(|drag| drag.id == id && drag.moved);

        // A box holding more than one window names each of them on the tab that
        // raises it, so the panel below does not name the one in front a second
        // time: two labels for one window, one directly under the other, and the
        // eye reads the pair as two things. What is left of the titlebar is what
        // a tab cannot carry — the buttons, and the handle beside them, which is
        // why the row itself stays whether or not it is named.
        let title = tabs.is_none().then(|| {
            html! {
                <>
                    {self.window_icon(kind)}
                    <span class="window-title-text">{self.window_title(kind)}</span>
                </>
            }
        });

        // A drop offering to make this box a group of two. **Said on the
        // titlebar, because the titlebar is the region** — `tab_target_at`
        // measures against that and the tab strip and against nothing else, so
        // lighting the whole panel offered a drop over the body of a window that
        // the body would not have taken.
        //
        // It is the fallback now rather than the answer: a box being offered a
        // drop grows its strip and says it with the ghost, which is the same
        // picture reordering a tab gives (see `render_tabs`). `tabs.is_none()`
        // is what leaves this for the case that has no strip to draw one in —
        // a box whose only window is the one being carried, which has nothing
        // left to put a real tab beside.
        let joining = matches!(
            self.dock_target,
            Some(DockTarget::Tab { group, .. }) if group == Group::of(id, &ui)
        ) && tabs.is_none();

        let (class, style) = if ui.maximized {
            (
                classes!(
                    "window",
                    "window-maximized",
                    dragging.then_some("window-dragging"),
                ),
                None,
            )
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
            // A docked box takes its side's height in the share the stacks
            // divide it into: equal until a divider is dragged. No window has a
            // height of its own any more, which is what makes "a window in a
            // sidebar fills it" a fact rather than a default nobody has dragged
            // away from yet. The centre is given no share at all and takes the
            // room, which is what the centre is for.
            (
                classes!("window", dragging.then_some("window-dragging")),
                share.map(|share| format!("flex: 0 0 {share}%; min-height: 0;")),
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
                <span
                    class="window-btn"
                    title={self.l10n.text("window-close")}
                    data-test="window-close"
                    onclick={on_close}
                >
                    <span class="icon x-mark" />
                </span>
            }
        });

        // The way back to where this window opens, and only where there is a way
        // back to offer: a window sitting where its kind puts it has nothing to
        // restore, and a button that is always there is one more thing to read
        // on every titlebar in the workspace.
        let restore = self.misplaced(kind, &ui).then(|| {
            html! {
                <span
                    class="window-btn"
                    title={self.l10n.text("window-restore-layout")}
                    data-test="restore-layout"
                    onclick={on_restore}
                >
                    <span class="icon arrow-uturn-left" />
                </span>
            }
        });

        html! {
            // `data-window` is what the browser tests read to say which windows
            // are up; see `crate::e2e`. It names what the window *shows* rather
            // than the identifier it now carries, because that is the question
            // being asked of it: a test looking for the settings wants the
            // settings, whichever window happens to be holding them.
            //
            // The vdom key is the identifier, which is what has to be stable
            // across renders: keying on what a window shows would reconcile a
            // window against a different one the moment two showed the same
            // thing.
            <div
                key={id.get() as u128}
                data-window={self.window_key(kind)}
                {class}
                style={style}
                ref={self.window_ref(id)}
            >
                // The panel: the framed thing the box holds, which is what a
                // resize handle hugs.
                //
                // The press that raises a box is *here* rather than on the box,
                // and that is the whole of why pressing a background tab used to
                // do nothing: a tab raises the window it names, and a handler on
                // the box would then catch the very same press on its way up and
                // raise whatever was already showing, putting the window back
                // in front of the one just asked for.
                <div class="window-panel" onmousedown={on_focus}>
                    <div
                        class={classes!(
                            "window-title",
                            joining.then_some("window-joining"),
                        )}
                        ref={self.title_ref(id)}
                        onmousedown={on_drag_start}
                        onauxclick={on_aux_close}
                        oncontextmenu={link.callback(move |e: MouseEvent| {
                            Msg::ShowWindowMenu(id, e)
                        })}
                        // See the tab's own release handler: a press that beats
                        // the render adding the catcher has to end somewhere,
                        // and this is the only element it can still be over.
                        onmouseup={on_release}
                    >
                        {title}

                        // **The tabs are in the titlebar, not above it.** They
                        // were a strip of their own outside the frame, which
                        // made a box with two windows a taller thing than a box
                        // with one and left the row hanging over the panel it
                        // belonged to. A tab names a window and so does a
                        // titlebar; they are one row, and `title` is what is
                        // drawn in the same place when there is only one.
                        {tabs}

                        <span
                            class="window-actions"
                            onmousedown={Callback::from(|e: MouseEvent| e.stop_propagation())}
                            // And the middle button, which the bar behind these
                            // now closes on: a press aimed at one of the buttons
                            // is that button's press and not the bar's, whichever
                            // button of the mouse it was made with. The second
                            // press of a double-click needs nothing more said:
                            // the bar counts that off its own `mousedown`, which
                            // the line above already stops.
                            onauxclick={Callback::from(|e: MouseEvent| e.stop_propagation())}
                        >
                            {self.window_tools(ctx, kind)}
                            {restore}
                            <span
                                class="window-btn"
                                data-test="window-float"
                                title={toggle_title}
                                onclick={on_toggle_float}
                            ><span class={toggle_icon} /></span>
                            <span
                                class={classes!("window-btn", ui.maximized.then_some("active"))}
                                data-test="window-maximize"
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
                            {close}
                        </span>
                    </div>
                    <div class="window-body">{body}</div>
                    {resize_handles}
                </div>
            </div>
        }
    }

    /// The buttons a particular window puts in its own titlebar, before the
    /// dock/minimize/close set every window has.
    ///
    /// The mixer's toolbar used to be a row across the top of the surface,
    /// costing it that much height for good. What is left of it is the one
    /// decision made while mixing rather than once (unlocking the surface),
    /// and a cog onto the page holding the rest.
    /// What the edit window is aimed at.
    ///
    /// This field alone, never the press that set it: a press is adopted into it
    /// the moment it arrives (see `SetOpenWindows`), so reading both would mean
    /// a press outliving what it did: a strip deleted from the titlebar would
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
    /// an aim at something that is gone, and the panel would draw a form for it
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
    /// routing window's filter is, so the answer lives here, where the aim is,
    /// rather than being reached for from inside the id.
    /// The glyph naming one window, in whatever colour that window has.
    ///
    /// **A mixer and a surface are the two windows with a colour of their own**,
    /// and each has one for the reason it has a name: to be told apart from the
    /// others of its kind. Two of them open as tabs read *Mixer*, *Mixer* and
    /// wear the same glyph, so the tab strip had exactly the problem the control
    /// menu had. Tinting the glyph says it in the room a tab has, which is a
    /// square — where a swatch beside the name would be one more thing on a row
    /// that already gives its names up first when it runs out of width.
    ///
    /// A mixer given over to a strip's routes is left plain: it is titled after
    /// whatever it is aimed at, which already tells it from everything else, and
    /// a colour on it would be a colour nobody can change.
    ///
    /// One helper rather than the four call sites each writing the span, because
    /// a tab, a ghost, a titlebar and the row in the windows menu are the same
    /// glyph and the day one of them disagrees is a bug nobody sees.
    fn window_icon(&self, kind: WindowKind) -> Html {
        let style = match kind {
            WindowKind::Surface(id) => {
                api::Style::new(api::Color::EMPTY, self.surfaces.color_of(id))
                    .icon_style()
                    .to_string()
            }
            WindowKind::Mix(view) if self.view.feeding(view).is_none() => {
                api::Style::new(api::Color::EMPTY, self.view.color_of(view))
                    .icon_style()
                    .to_string()
            }
            _ => String::new(),
        };

        html! {
            <span class={classes!("icon", kind.icon())} {style} aria-hidden="true" />
        }
    }

    fn window_title(&self, id: WindowKind) -> AttrValue {
        // A surface is titled after itself, for the reason a mixer is titled
        // after its view: it is what tells two of them apart on a row of tabs,
        // and renaming one is a change to the arrangement rather than to the
        // box holding it.
        if let WindowKind::Surface(surface) = id {
            return self.surfaces.name_of(surface, &self.l10n);
        }

        // A mixer is titled after the view it is showing, which is what tells
        // two of them apart on a row of tabs. The name is the view's rather than
        // the window's: renaming a tab is a change to the arrangement it holds.
        if let WindowKind::Mix(view) = id {
            // Except the one that is not a view of the desk at all: a mixer
            // given over to a bus's sends is named after that bus, since what it
            // is showing is one strip's sources and "Mixer 2" says nothing about
            // which. A target that has gone falls through to the ordinary name:
            // the window is on its way out (`App::close_sends`), and a title
            // naming a bus that is no longer there is worse than a plain one.
            if let Some(feeding) = self.view.feeding(view) {
                // The name *and* which way it is being read, because a strip has
                // two sets of routes and a title saying only which strip would
                // be the same title for both of them.
                let named = match feeding {
                    Feeding::Dca(dca_id) => {
                        let dcas = self.global.dcas().borrow();
                        dcas.get(&dca_id)
                            .map(|dca| (dca.name.clone(), "window-mix-rides"))
                    }
                    Feeding::Routes(strip, flow) => {
                        let name = match strip {
                            StripKey::Port(_, id) => {
                                let ports = self.global.ports().borrow();
                                ports.get(&id).map(|port| port.name.clone())
                            }
                            StripKey::Bus(id) => {
                                let buses = self.global.buses().borrow();
                                buses.get(&id).map(|bus| bus.name.clone())
                            }
                            // A DCA is never a route; see `Feeding`.
                            StripKey::Dca(_) => None,
                        };

                        name.map(|name| {
                            (
                                name,
                                match flow {
                                    Flow::Receives => "window-mix-receives",
                                    Flow::Sends => "window-mix-sends",
                                },
                            )
                        })
                    }
                };

                if let Some((name, message)) = named {
                    return AttrValue::from(
                        self.l10n.msg(message, &args([("name", name.as_str())])),
                    );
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

            return AttrValue::from(
                self.l10n
                    .msg("window-session-target", &args([("name", name.as_str())])),
            );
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

        AttrValue::from(
            self.l10n
                .msg("window-config-target", &args([("name", name.as_str())])),
        )
    }

    /// What the strip the edit window is aimed at is called.
    fn config_name(&self, target: ConfigTarget) -> Option<String> {
        match target {
            ConfigTarget::Port(port_id) => {
                Some(self.global.ports().borrow().get(&port_id)?.name.clone())
            }
            // A route is named after *both* ends, unlike its strip, which is
            // named after its source: the send is the pairing, and the window
            // used to say so in a heading of its own beneath this one. With that
            // gone, the pair has to be here or it is nowhere.
            ConfigTarget::BusInput(bus_id, port_id) => {
                let from = self.global.ports().borrow().get(&port_id)?.name.clone();
                let to = self.global.buses().borrow().get(&bus_id)?.name.clone();

                Some(self.l10n.msg(
                    "config-route-name",
                    &args([("from", from.as_str()), ("to", to.as_str())]),
                ))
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
    /// one: a session with no name is the common case right after making one,
    /// and a titlebar reading `Session · ` says less than nothing.
    fn session_name(&self, session_id: SessionId) -> Option<AttrValue> {
        let sessions = self.global.sessions().borrow();
        let session = sessions.get(&session_id)?;

        if session.name.is_empty() {
            return Some(self.l10n.text("session-unnamed"));
        }

        Some(AttrValue::from(session.name.clone()))
    }

    /// What the edit window's own buttons act on: the routes of whatever it is
    /// aimed at, and the noun to call it when asking whether to delete it.
    ///
    /// `None` for a route through a bus, which is neither a port nor a bus: it
    /// has no routes of its own to show and nothing to delete, being the pairing
    /// of two things that do.
    fn config_actions(&self, target: ConfigTarget) -> Option<(RoutingFilter, AttrValue)> {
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
            // A DCA is wired to nothing (it carries no signal), so it has no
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

    /// The button that opens what this window's subject has actually got stored.
    ///
    /// Offered by the windows that show a thing livemix keeps a keyed row for,
    /// the same way the links window offers the rules behind its cells: what is
    /// on screen is the thing as livemix is *using* it, and this is the thing as
    /// livemix wrote it down. It is the pair that makes either worth having.
    fn raw_button(&self, ctx: &Context<Self>, target: api::RawTarget) -> Html {
        let window = WindowKind::Raw(target);

        html! {
            <span
                class="window-btn"
                title={self.l10n.text("window-raw-open")}
                data-test="show-raw"
                onclick={ctx.link().callback(move |_: MouseEvent| Msg::Press(window, Press::Show))}
            >
                <span class={classes!("icon", window.icon())} />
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

        // An effect's controls say what each parameter *is*; what is stored
        // against it is a number under a key, and a descriptor decides what the
        // one means in terms of the other. This is the button that shows the
        // second, exactly as the links window offers the rules behind its cells.
        if let WindowKind::Plugin(host, plugin) = id {
            // And where this effect is *wired*: what is keyed into its detector,
            // and where its outputs are delivered. Reached from here for the
            // links window's reason — an effect's own window is where somebody
            // notices that its detector is listening to the wrong thing, and it
            // has no row of its height to spare for a toolbar of its own.
            let routes = WindowKind::Routing(RoutingFilter::effect(host, plugin));

            return html! {
                <>
                    <span
                        class="window-btn"
                        title={self.l10n.text("window-routing-open")}
                        data-test="show-routes"
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::Press(routes, Press::Show)
                        })}
                    >
                        <span class={classes!("icon", routes.icon())} />
                    </span>

                    {self.raw_button(ctx, api::RawTarget::Plugin { host, id: plugin })}
                </>
            };
        }

        // The settings window's own rows, which is where this window came from:
        // it was the last page of that rail until a page proved unable to be
        // aimed at anything but the machine.
        if id == WindowKind::Settings {
            return self.raw_button(ctx, api::RawTarget::Global);
        }

        // **The session's rows, and only for the session being looked
        // through.** A client reads and writes the settings of the session it
        // has joined and of no other — that is what `api::ConfigScope::Session`
        // means on both ends of the wire — so a button offered over somebody
        // else's session would open a window showing this one's.
        if id == WindowKind::Session && self.session_aim() == Some(ctx.props().session) {
            return self.raw_button(ctx, api::RawTarget::Session);
        }

        // A window narrowed to one part of the graph can be widened back to all
        // of it. In the titlebar because what it clears is the window's own
        // identity (the filter is *what this window is*, not a setting inside
        // it), and because a matrix has no row of its height to spare for a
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
            // The same [`Confirm`] every other removal puts up, rather than a
            // menu assembled here: two spellings of one question are two
            // gestures the moment either of them is touched.
            let confirm = self.confirm_remove.then(|| {
                html! {
                    <Confirm
                        prompt={self.l10n.text("config-remove-prompt")}
                        cost={self.l10n.msg(
                            "config-remove-cascade",
                            &args([("noun", noun.as_str())]),
                        )}
                        action={self.l10n.text("config-remove")}
                        anchor={self.remove_anchor.clone()}
                        onconfirm={link.callback(|()| Msg::RemoveTarget)}
                        oncancel={link.callback(|()| Msg::ArmRemove(false))}
                        test="config-remove-confirm"
                    />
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

        // A control surface carries the same pencil, and it earns it twice over:
        // every cell on one is a working control, so a press is either working
        // it or moving it, and the lock is the only thing that says which.
        if let WindowKind::Surface(surface) = id {
            let editing = self.surfaces.editing(surface);

            return html! {
                <span
                    class={classes!("window-btn", editing.then_some("active"))}
                    title={self.l10n.text(if editing {
                        "surface-editing-hint"
                    } else {
                        "surface-edit-hint"
                    })}
                    aria-pressed={editing.to_string()}
                    data-test="surface-edit"
                    onclick={
                        link.callback(move |_: MouseEvent| {
                            Msg::SetSurfaceEditing(surface, !editing)
                        })
                    }
                >
                    <span class="icon pencil-square" />
                </span>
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

    /// The row of tabs one box wears, when more than one window is taking turns
    /// in it.
    ///
    /// **Every box, not only the centre's.** A box holding two windows shows
    /// which two and which is up, wherever it is: that is what a group *is*,
    /// and the centre was only ever the first place one could be made.
    ///
    /// The strip stays out for the whole of a drag rather than only while the
    /// pointer is over it, because the strip is the target: one that appears
    /// when aimed at and vanishes when missed is one whose region moves while it
    /// is being aimed for. The drag that reveals it is usually its own tab being
    /// pulled out, which is what leaves a single window behind.
    fn render_tabs(
        &self,
        ctx: &Context<Self>,
        stack: &[api::WindowId],
        front: Option<api::WindowId>,
        dropping: Option<usize>,
    ) -> Option<Html> {
        // A box holding one window has no strip, and a drag does not give it
        // one. Growing a strip on *every* box the moment a drag begins is a row
        // of tabs appearing on every panel in the workspace, under a gesture
        // being aimed at those very panels.
        //
        // **Except on the one box the drop is actually offered to**, which is
        // where the answer has to be. A ring round the titlebar was the whole of
        // what said "this becomes a tab", and it says *something is offered*
        // without saying what: the picture for joining a box was one thing when
        // the box already had tabs (the ghost, drawn in the row at the place it
        // would take) and another when it had one window. So a lone box grows
        // its strip while it is the target — the window it holds, and the ghost
        // beside it — which is the same indicator dragging a tab along its own
        // row gives, and the answer to "there is no indication that dropping on
        // a title makes a tab".
        //
        // It costs no height: a strip lives *in* the titlebar and stands where
        // the title would have (`title` is `tabs.is_none()` in `render_window`),
        // which is what `mixer::a_tab_row_is_part_of_the_titlebar` asserts. So
        // nothing under the pointer moves — which was the objection, and it was
        // an objection to growing the row on boxes nobody is aiming at.
        if stack.len() < 2 && dropping.is_none() {
            return None;
        }

        // What the drag is carrying, which is still standing in this row: a tab
        // is not moved until the drop any more than a box is.
        //
        // **Unless the drop being offered is in this very row**, and then it
        // steps aside for its own ghost — see `mark` below. A tab and the ghost
        // of where that same tab would land are two pictures of one thing, and
        // the row is then one longer than it can ever actually be.
        let carried = self
            .drag
            .filter(|drag| drag.moved)
            .map(|drag| drag.id)
            .filter(|id| stack.contains(id));

        // A drop is offered as a place in the row the tab being dragged has
        // *left*, and this row is the one it is still in. So the one is walked
        // to find the place in the other, counting only the tabs that would
        // still be there. The same remapping the column does for a box being
        // carried past its own dock; see `mark` in `view`.
        let mark = dropping.map(|slot| {
            let mut remaining = slot;

            for (index, id) in stack.iter().enumerate() {
                if carried == Some(*id) {
                    continue;
                }

                if remaining == 0 {
                    return index;
                }

                remaining -= 1;
            }

            stack.len()
        });

        // The tab the drop would make, drawn in the row at the place it would
        // take, with everything after it shifted along to make the room. It was
        // a mark on the edge of the tab it would land beside, which says
        // *between these two* and leaves the eye to work out the rest — and the
        // rest is the whole question when what is being aimed at is a row that
        // is about to hold one more thing.
        //
        // The worry that kept it a mark was that a row which moves under the
        // pointer is a row the pointer cannot aim along. It converges instead of
        // chasing: inserting the ghost moves every tab from its place onward by
        // exactly the ghost's own width, so a pointer that read *past* a
        // midpoint reads past it again once that midpoint has slid away from it,
        // and one that read short of a midpoint reads short of it again once it
        // has slid nearer. The answer can only move towards the place that
        // produced it, never back and forth across it.
        let ghost = mark
            .and(self.drag)
            .and_then(|drag| self.kind(drag.id))
            .map(|kind| {
                html! {
                    <div key="tab-ghost" class="tab tab-ghost" aria-hidden="true">
                        {self.window_icon(kind)}
                        <span class="tab-text">{self.window_title(kind)}</span>
                    </div>
                }
            });

        let mut tabs = Vec::with_capacity(stack.len() + 1);

        for (index, id) in stack.iter().copied().enumerate() {
            if mark == Some(index) {
                tabs.extend(ghost.clone());
            }

            // **The tab being carried gives its place to its own ghost.** While
            // the drop is aimed somewhere else the tab stays where it is, dimmed
            // — a drag moves nothing until it is dropped, and the row it came
            // from has to go on saying what is in it. Aimed *here*, the two are
            // the same tab drawn twice: one where it is and one where it would
            // be, in a row that would then be one longer than it can end up.
            //
            // It also makes the row keep its width through the gesture, since
            // the ghost is the same tab: what moves is which side of its
            // neighbours it is on, which is the whole of what is being decided.
            if carried == Some(id) && mark.is_some() {
                continue;
            }

            let Some(kind) = self.kind(id) else {
                continue;
            };

            let onclick = ctx.link().callback(move |_: MouseEvent| Msg::Focus(id));

            // A tab is the window, so it is dragged like its titlebar: the same
            // drag, the same ghost tab saying where it lands, and the same drop
            // that would have moved it to another dock moves it along this row
            // instead. Below the drag threshold nothing is pulled out and the
            // press is still just a press, which is what leaves `onclick` doing
            // what it did.
            //
            // The middle button closes the tab, as it does everywhere else tabs
            // are. Taken on mousedown as well as on the click, because the
            // browser's own middle-click gesture (autoscroll) starts there and
            // would otherwise be armed over the surface, and a middle press is
            // never a drag, so this is also what keeps it from starting one.
            let ondrag = ctx.link().callback(move |e: MouseEvent| {
                // **The titlebar is above it now**, and it drags the box. A
                // press on a tab is a press on *that* window — the two handlers
                // would otherwise both take the same press and start two drags,
                // the tab's and the box's, from one gesture. The same thing
                // `.window-actions` does for the buttons beside these.
                e.stop_propagation();

                if e.button() == MIDDLE_BUTTON {
                    e.prevent_default();
                    return Msg::Nothing;
                }

                // And the right one is the menu's; see `SECONDARY_BUTTON`.
                if e.button() == SECONDARY_BUTTON {
                    return Msg::Nothing;
                }

                Msg::DragStart(id, DragFrom::Tab, e)
            });

            let onauxclick = ctx.link().batch_callback(move |e: MouseEvent| {
                // The titlebar behind this row closes on the middle button too,
                // and a tab is a press on *that* window: both handlers taking
                // one press would close the tab and then whatever was in front
                // of it.
                e.stop_propagation();

                (e.button() == MIDDLE_BUTTON && kind.closable()).then(|| {
                    e.prevent_default();
                    Msg::Close(kind)
                })
            });

            // The other half of the race the comment on `Msg::DragStart`
            // describes. The catcher is what normally hears the release, but it
            // is put there by a render, and a quick press releases before that
            // render lands — so the `mouseup` arrives here instead, on the very
            // element the press started on. Without this it arrives nowhere, the
            // gesture never ends, and the catcher that appears a moment later
            // sits over the whole viewport swallowing every press after it.
            //
            // Exactly one of the two fires: while the catcher is up it is on
            // top, and while it is not, this is.
            let onrelease = ctx.link().callback(|_: MouseEvent| Msg::DragEnd(true));

            // The keyboard half of what a `<div>` gives up by not being a
            // `<button>`; see the tab's own markup for why it is one.
            let onkeydown = ctx.link().batch_callback(move |e: KeyboardEvent| {
                matches!(e.key().as_str(), "Enter" | " ").then(|| {
                    e.prevent_default();
                    Msg::Focus(id)
                })
            });

            // **A tab closes from the tab**, which is what every row of them
            // has: middle-clicking is a gesture you have to know, and the bar's
            // own button closes whatever is in *front*, so a background tab
            // could only be closed by raising it first.
            //
            // Shown on the tab in front and on the one under the pointer, and
            // never allowed to shrink — the row gives up its names first, and a
            // cross that shrank with them would be a target too small to hit on
            // exactly the crowded row that most needs one.
            let close = kind.closable().then(|| {
                html! {
                    <button
                        type="button"
                        class="tab-close"
                        title={self.l10n.text("window-close")}
                        data-test="tab-close"
                        // The row behind this drags and raises: a press aimed at
                        // the cross is the cross's alone, whichever way it is
                        // pressed.
                        onmousedown={Callback::from(|e: MouseEvent| e.stop_propagation())}
                        onclick={ctx.link().callback(move |e: MouseEvent| {
                            e.stop_propagation();
                            Msg::Close(kind)
                        })}
                    >
                        <span class="icon x-mark" aria-hidden="true" />
                    </button>
                }
            });

            tabs.push(html! {
                // **A `<div>` rather than a `<button>`**, and the only element
                // here that gives that up: a tab holds a second control now, and
                // a button inside a button is markup the browser takes apart.
                // What a button is is stated by hand instead — the role, the tab
                // stop and the two keys — exactly as `components::Block` does,
                // and for the same reason.
                <div
                    // Keyed, so that the ghost opening a place in the row is one
                    // insertion rather than every tab after it being patched
                    // into the node its neighbour was drawn in.
                    key={id.get() as u128}
                    role="tab"
                    tabindex="0"
                    ref={self.tab_ref(id)}
                    class={classes!(
                        "tab",
                        (front == Some(id)).then_some("active"),
                        (carried == Some(id)).then_some("tab-dragging"),
                    )}
                    aria-selected={(front == Some(id)).to_string()}
                    // The window this raises, named the way the window's own
                    // chrome names itself — a tab is the only handle there is on
                    // one that is behind another.
                    //
                    // Under its own attribute rather than `data-window`, because
                    // that one means *this is the window*: a box with two tabs
                    // would otherwise answer to a window's name twice, once for
                    // the panel and once for the tab that raises it, and every
                    // count of them would be off by however many tabs it had.
                    data-tab={self.window_key(kind)}
                    // **What a tab is called, whatever is left of it.** A row
                    // too narrow for its titles shrinks them away until each tab
                    // is its icon, and an icon is not a name — so the name is on
                    // the tab itself, where a hand resting on it finds it.
                    title={self.window_title(kind)}
                    onmousedown={ondrag}
                    onmouseup={onrelease}
                    // A tab's menu is *that* window's, which is the whole reason
                    // a row of tabs has one: the window a background tab names
                    // has no bar of its own on screen to right-click.
                    oncontextmenu={ctx.link().callback(move |e: MouseEvent| {
                        Msg::ShowWindowMenu(id, e)
                    })}
                    {onkeydown}
                    {onauxclick}
                    {onclick}
                >
                    {self.window_icon(kind)}
                    <span class="tab-text">{self.window_title(kind)}</span>
                    {close}
                </div>
            });
        }

        // A drop past the last tab lands on the end of the row, which is the one
        // place the walk above has no tab to put it before.
        if mark == Some(stack.len()) {
            tabs.extend(ghost);
        }

        Some(html! {
            <div class="window-tabs" role="tablist">
                { for tabs }
            </div>
        })
    }

    /// Put the analyzer on screen, having just been told something is being
    /// analyzed.
    ///
    /// **The one window nothing opens is the one that has to be made here.**
    /// Every other panel arrives through `OpenWindows`, and the loop in
    /// [`Msg::SetOpenWindows`] is what gives a window that has never been seen a
    /// record and somewhere to stand. The analyzer is in no such set — its
    /// presence is derived from whether anything is being analyzed — so
    /// [`Self::rta_open`] alone left `present_windows` filtering a map with
    /// nothing of that kind in it, and pressing the analyzer on a strip turned
    /// the analysis on and drew no panel whatsoever.
    ///
    /// Placed by the same two rules an open follows, for the same reasons: a
    /// window no hand has aimed belongs where it opens, and a maximized box
    /// takes it as a tab rather than leaving it behind one.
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

        // In front of whatever it shares a box with. A panel that opened behind
        // a tab would be the same press doing nothing, one step further on.
        self.raise(id);

        // Written now rather than left dirty, because `load_layout` runs
        // immediately after this and rebuilds the map from the rows: the record
        // survives either way (a dirty one is carried across), but writing it
        // is what makes the analyzer come back where it was left.
        self.persist_dirty();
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
        let _plugins = global.on_plugins(link.callback(|_| Msg::Changed));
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

        let (surfaces, _surfaces_handle) = ctx
            .link()
            .context::<SurfaceView>(ctx.link().callback(Msg::SetSurfaceView))
            .expect("missing surface view");

        // The surface as it ships, before anything stored is read over it. A
        // session that has never been arranged announces no layout at all, so
        // there is nothing arriving to put a mixer up, and a workspace that
        // came up empty would have no way back, since what opens the windows is
        // in the windows. This used to be installed by `changed` on the way to
        // being ready; the app now draws this component only once it is, so it
        // is what the component starts life holding.
        let default = DecodedLayout::shipped(global.server().borrow().satellite);

        let mut manager = Self {
            global,
            _global_handle,
            _ports,
            _buses,
            _dcas,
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
            confirm_remove: false,
            remove_anchor: NodeRef::default(),
            viewport_listener: None,
            windows: default.windows,
            window_refs: RefCell::new(HashMap::new()),
            tab_refs: RefCell::new(HashMap::new()),
            title_refs: RefCell::new(HashMap::new()),
            plugin_selects: RefCell::new(HashMap::new()),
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
        // and this would never run, which was invisible only for as long as the
        // mixer was on screen unconditionally. Now that it is an ordinary
        // window, a surface nobody has arranged has to be given the one it ships
        // with, or it comes up empty.
        if ctx.props().session != old.session || !old.ready {
            self.apply_layout(self.shipped());
            self.layout_payload = None;

            // And what this browser had changed and not yet written goes with
            // them. `load_layout` re-applies every dirty window *over* what
            // arrives — rightly, since a gesture moves faster than it can be
            // written — but a window edited in the session being left is not an
            // unwritten edit to the session being joined: it names a window that
            // is not in this arrangement at all.
            //
            // Left behind, the entry never clears (only a write clears one, and
            // there is nothing here to write), so it is re-applied over the
            // stored row on *every* load from then on. That is what made a
            // session forget its arrangement after having been left once: the
            // settings window came back from its row saying it was open, and was
            // closed again by the record of it having been closed on the way out.
            self.dirty.borrow_mut().clear();
            self.stored.borrow_mut().clear();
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
                    self.open_analyzer();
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
                // something else, which is what "in place" always meant and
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
                //
                // **Behind the same gate the opens are behind**, and for a
                // sharper reason than symmetry: a set that arrives without the
                // revision having moved is not somebody closing a window, it is
                // the app restating what it holds — a join, a reconnect, or this
                // manager's own publication coming back round. Read as presses,
                // a *stale* restatement closes everything it does not mention,
                // which is what left a session joined from another one showing
                // nothing at all: `changed` publishes the shipped arrangement on
                // its way past (`apply_layout`), the session's own arrangement
                // is published behind it, and the first of those is what came
                // back — naming a mixer this session does not have and closing
                // every window it does.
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

                // A press that named a device to configure aims the settings
                // window *and* turns it to the page that can do it: a window
                // opened on whichever page it was left on, holding an aim it is
                // not showing, is a press that appeared to do nothing.
                if let Some(device) = self.open_windows.device_of() {
                    let id = self.find_or_create(WindowKind::Settings);

                    if let Some(ui) = self.ui_mut(id) {
                        if ui.settings_device.as_deref() != Some(&*device) {
                            ui.settings_device = Some(device);
                        }

                        ui.settings_tab = SettingsTab::Audio;
                    }
                }

                if should_persist {
                    for kind in opened {
                        // The query that keeps every "there is one of that
                        // window" rule: a press asks to see something, and this
                        // takes over the window already showing it rather than
                        // making a second one. Asked of the *slot* and not of
                        // the exact kind, so a window narrowing to a part of
                        // what it already shows counts as the window it is: see
                        // `find_slot`.
                        let id = self.find_or_create(kind);

                        if let Some(window) = self.windows.get_mut(&id) {
                            window.open = true;
                        }

                        self.dirty.borrow_mut().insert(id);

                        // **A window opens as a tab of what is already there.**
                        // The dock it lands in is one column, and a window
                        // opened into a share of it is a panel that is shorter
                        // for every one opened before it: the arrangement that
                        // used to be answered by minimizing the rest, which
                        // left a column of titles and one panel. As a tab it
                        // has the whole of the box, and what was there is one
                        // press away rather than one press from being restored.
                        //
                        // The first box of the dock, since the top of a column
                        // is where the thing just asked for belongs; and only
                        // when there is one, because a dock holding nothing has
                        // no box to be a tab of.
                        //
                        // **Every open, until a hand has said otherwise.** The
                        // gate used to be whether the window had a *record*,
                        // which is a different question and one that answers
                        // wrongly twice over: a record is conjured by anything
                        // that merely aims a window (see `WinUi::arranged`), so
                        // the sidechain grid and the effect rails opened as a
                        // box of their own at the top of the column rather than
                        // as a tab; and a window that was only closed came back
                        // wherever the arrangement had since left it. What is
                        // being kept is a placement somebody chose, and that is
                        // exactly what `arranged` says.
                        if !self.ui(id).arranged {
                            // **And a maximized box takes it as a tab.** A
                            // maximized window is drawn over the whole
                            // workspace, so a window placed into a dock behind
                            // one opens where nothing can be seen: the press
                            // does something, and the something is invisible
                            // until the box is un-maximized. Joining the box is
                            // the same answer `place_in_dock` gives for a dock
                            // that already holds something — what is there is
                            // one press away — said for the one arrangement
                            // where "what is there" is everything.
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
                    }

                    // Whatever the press asked to see is brought forward, opened
                    // by it or not. Being open is not being looked at: the
                    // windows of a box take turns, so a press naming one sitting
                    // behind another is a press that would otherwise do nothing.
                    //
                    // Right everywhere else too, and cheap: boxes do not overlap
                    // in a dock, so all this decides is which tab is up and which
                    // floating box is on top.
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
            Msg::SetSurfaceEditing(id, editing) => {
                self.surfaces.set_editing(id, editing);
                false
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

                // Gone, so the window stops being aimed at it, and says so, as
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
            // On the keying window's own row, like every other aim. It was a
            // field of the layout while "there is one of that window" was a fact
            // about identity; it is a rule the manager keeps now, so the answer
            // lives where the window does.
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
            // And what it has unfolded, on the same row. How far a matrix has
            // been opened out used to be the component's alone, which meant a
            // stereo bus opened on one screen stayed collapsed on the screen
            // beside it, and closing the window forgot the lot.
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
                    // The dock button has no pointer position to target, so the
                    // box goes under whatever the dock it came out of is
                    // holding, as a stack of its own, since a press that named
                    // no box to join has not asked to be a tab of one.
                    let stacks = self.docked_stacks(ui.dock, Some(id));
                    let index = stacks.len();
                    dock_window_at(&mut self.windows, ui.dock, stacks, &[id], index);
                    self.dirty
                        .borrow_mut()
                        .extend(docked_ids(&self.windows, ui.dock));
                }

                // Either way round: popping a window out and putting it back are
                // both a hand saying where it goes, and the second is the one
                // that would otherwise be undone — a window docked by this
                // button stands up as a box of its own at the *bottom* of the
                // column, which the next open would tab back to the top.
                self.mark_arranged(id, true);
                self.raise(id);
                self.persist_dirty();
                true
            }
            // Everything about *where* a window is, put back at once. What it is
            // showing and what it is aimed at are untouched: this is a window
            // that has ended up somewhere it cannot be worked with, not one
            // showing the wrong thing.
            Msg::RestoreLayout(id) => {
                let Some(kind) = self.kind(id) else {
                    return false;
                };

                let default = kind.default_ui();

                // Out of the box it was taking turns in before anything else,
                // exactly as `float_at` does it: placement is carried across
                // every window of a box, so one put back while still naming its
                // region takes the rest of the box along with it.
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

                // Into the dock it opens in, exactly as a window that has never
                // been placed arrives there: as a tab of the box at the top of
                // it, or standing one up where the dock is empty. That is what
                // `place_in_dock` is, and it is also what clears `floating`.
                let side = self.dock_for(kind);
                self.place_in_dock(id, side);
                // Back to a window nobody has placed, which is what this button
                // means: not one more arrangement, but the giving up of the one
                // that was made. Otherwise the way back would hold only until
                // the panel was closed, and the next open would put it wherever
                // the drag that went wrong had left it.
                self.mark_arranged(id, false);
                self.raise(id);
                self.persist_dirty();
                true
            }
            // Focusing renumbers every window's `z`, so every row moved.
            //
            // A tab and a titlebar have both already answered the press by the
            // time this arrives (see `Msg::DragStart`, which is where a press
            // takes effect), so this is usually a raise that changes nothing.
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
            // Maximizing is the whole box, not the window showing in it: the
            // tabs go over the workspace with it, so the others are still one
            // press away rather than stranded in a dock that is no longer on
            // screen.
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

                // A press is a press on what is *there*, so this reads the set
                // and flips it rather than being told which way to go; see the
                // house rule about `Msg::ToggleMute`.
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
            // **Written on the release**, which is what the panel reports: a
            // seam is dragged through a hundred positions on the way to the one
            // worth remembering, and every one of these is a config row.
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
            // **A press on a tab or a titlebar takes effect here**, on the way
            // down, and is written here, not on the click that follows it.
            //
            // There may not be one. A drag is caught by a `.window-drag-catcher`
            // over the whole viewport, and this is what puts it there, so the
            // `mouseup` after a plain press lands on the catcher rather than on
            // the tab. The browser then delivers the `click` to whatever the two
            // have in common, which is neither of them, and `Msg::Focus` never
            // arrives. That it *sometimes* did, when the release beat the
            // render that adds the catcher, is what made pressing a tab in the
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
                self.stack_resize = None;
                self.dock_target = None;

                if self.raise(id) {
                    self.persist_dirty();
                }

                // What was taken hold of, not what it names: a background tab's
                // window is not on screen at all, so measuring its panel would
                // be measuring a node that has been taken out of the document
                // and pinning the window to the corner.
                //
                // A tab is measured wherever its box is, floating included. The
                // box is what a floating window's stored corner is the corner
                // of, so a tab pulled off one would otherwise come away at that
                // corner rather than under the pointer that took hold of it.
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

                // Below the threshold the press is still a press: a click on a
                // tab must not take the window out of the box it is a tab of,
                // and a click on a titlebar must not light the workspace up
                // with drop targets.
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

                // **A docked box is not touched until the drop.** It keeps its
                // dock, its place in the column and its share for the whole
                // gesture, and what follows the pointer is a ghost of it; see
                // `Drag::x`. What is being carried is said by dimming the box
                // it came out of rather than by moving it, because everything
                // the drop is aimed at is measured off boxes that are on
                // screen, including the ones this window is sharing a dock
                // with.
                //
                // A window that is *already* floating is over the workspace
                // rather than in it, so moving it displaces nothing and it
                // follows the pointer as it always did.
                //
                // Unless it is being carried by a *tab*, which is one window out
                // of that box rather than the box: everything about where a box
                // is is carried by every window in it, so moving one would take
                // the rest of the box along with the tab being pulled off it.
                // That box stays put and the ghost does the moving, exactly as a
                // docked one does.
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
                    // **A titlebar carries the box and everything taking turns
                    // in it**, which is what `DragFrom` has said all along and
                    // what the drop did not do: every placement below named the
                    // one window the bar happened to be showing, so a box
                    // dragged by its bar arrived somewhere holding one tab and
                    // left the rest of itself behind in the dock. A *tab* is the
                    // gesture that takes a box apart, and it is the only one.
                    //
                    // In the order the tabs are drawn, and read before anything
                    // is moved: what is being carried is the box as it stood
                    // when it was let go of.
                    let carried = match drag.from {
                        DragFrom::Titlebar => {
                            self.group_members(Group::of(drag.id, &self.ui(drag.id)))
                        }
                        DragFrom::Tab => vec![drag.id],
                    };

                    let placed = match dock_target.filter(|_| allow_dock) {
                        // Let go over the very place it is standing. Nothing to
                        // apply and nothing to record: a gesture that decided
                        // where a window goes and decided where it already was
                        // has not arranged anything.
                        Some(DockTarget::Stay) => false,
                        // A box of its own, dividing the side between the stacks
                        // that were there and this one.
                        Some(DockTarget::Stack { side, index }) => {
                            let stacks = self.docked_stacks(side, Some(drag.id));
                            dock_window_at(&mut self.windows, side, stacks, &carried, index);
                            self.dirty
                                .borrow_mut()
                                .extend(docked_ids(&self.windows, side));
                            true
                        }
                        // A turn in a box that is already there. Everything
                        // about where that box is comes across with it: this is
                        // one box now, and a box is one box for exactly as long
                        // as its windows agree about where it is.
                        Some(DockTarget::Tab { group, index }) => {
                            let mut group = group;

                            for (offset, member) in carried.iter().copied().enumerate() {
                                self.join_group(member, group, index + offset);

                                // The box a member has just joined is the box the
                                // next one joins. Asking the original group again
                                // would mint a second region for a box that was
                                // one window before the first arrival, and the
                                // rest of the carried box would land beside the
                                // one that went in rather than in it.
                                group = Group::of(member, &self.ui(member));
                            }

                            true
                        }
                        // Carried out of its dock and let go over nothing, which
                        // is the whole of how a window comes to float: nothing
                        // opens floating, so where one floats is always
                        // somewhere it was put.
                        //
                        // Here rather than as the pointer moved, because the
                        // dock it is leaving has to stay exactly as it was until
                        // the gesture is finished. `allow_dock` is false when
                        // the pointer left the browser window instead of being
                        // let go: that is a drag abandoned, and abandoning one
                        // leaves everything where it was.
                        //
                        // A tab pulled off a box that is *already* floating
                        // lands the same way: the box it was taking turns in is
                        // not a place it is still in once it has been dropped
                        // somewhere else, and a floating box is a box.
                        None if allow_dock
                            && drag.moved
                            && (drag.undock
                                || (drag.from == DragFrom::Tab
                                    && self.ui(drag.id).region.is_some())) =>
                        {
                            self.float_at(drag, &carried);
                            true
                        }
                        // A floating box carried about the screen was already
                        // moved as the pointer went (`Msg::DragMove` writes the
                        // corner live, since there is no dock for it to be
                        // taken out of), so there is nothing left to do here —
                        // but it is still a hand deciding where the window
                        // goes, and it is the corner it was let go at that the
                        // next open must not undo.
                        None => allow_dock && drag.moved && self.ui(drag.id).floating,
                    };

                    // A drop is a hand deciding where this window goes, so it
                    // stays there from now on rather than being placed again on
                    // the next open. Never for a drag that decided nothing: one
                    // let go over the very box it started in, or abandoned by
                    // the pointer leaving the browser, has left everything
                    // exactly where it was.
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
                // The press that evens the dock up is the second of a pair, and
                // the first of them began a resize. Ending it here is what stops
                // the reset being dragged straight back out from an origin two
                // presses old.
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
                // See `EvenDock`: the press before this one began a resize.
                self.stack_resize = None;

                // Both of them, because a seam is what the two of them share —
                // the same rule the drag follows. With no share of their own
                // they divide what the stacks that *have* been dragged to a
                // size leave over, which is what makes this the way back rather
                // than a second number to have to undo.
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

                let layout = self.shipped();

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
                // not defined in terms of it (the centre is what the two leave
                // over), so there is nothing about it to write.
                self.persist_dock(resize.side);
                true
            }
            Msg::StackResizeStart(side, index, e) => {
                // Every dock, the centre included. A centre holding one box has
                // no seam at all (there is nothing to draw one between), but
                // one that has been divided is a column like any other, and a
                // column whose boxes could not be resized would be one stuck at
                // the halves the drop happened to leave.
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

                // Resolved rather than read back, so the first drag of a divider
                // in a column nobody has touched starts from the equal shares
                // that column is actually showing.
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

                // Measured against the dock rather than the viewport: the seam
                // divides the dock, and a drag of half its height should move it
                // half way whatever else is on screen.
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

                // Both stacks, because a seam is what the two of them share:
                // written to one only, the column adds up to something other
                // than the dock and the browser makes the difference up
                // somewhere nobody asked it to.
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
            Msg::CloseOthers(id) => {
                // Every window taking turns in this one's box but this one, in
                // the order they are drawn. Read out first, because closing one
                // is what changes the box.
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
                // The browser's own menu over a titlebar offers a page's
                // gestures — reload, view source, save — none of which is what
                // a hand aiming at a window's bar is asking for.
                e.prevent_default();
                e.stop_propagation();

                self.window_menu = Some((id, (e.client_x() as f64, e.client_y() as f64)));
                true
            }
            Msg::HideWindowMenu => self.window_menu.take().is_some(),
            Msg::WebSocketError(error) => {
                self.errors.emit(Error::from(error));
                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        // A box that is not in a dock: floating, or drawn over the workspace. A
        // box rather than a window, because taking turns is a property of the
        // box: a floating group is one titlebar with two tabs under it, exactly
        // as a docked one is.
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

        let mut floating = Vec::new();
        let mut maximized = Vec::new();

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

            // A maximized box is drawn over the whole workspace, so it leaves
            // the dock it is in rather than stretching it. Where it belongs is
            // untouched, which is what putting it back means.
            if window.ui.maximized {
                maximized.push(node);
            } else {
                floating.push(node);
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
            self.stack_resize.map(|_| {
                html! {
                    <div
                        class="window-drag-catcher window-resizing-south"
                        onmousemove={ctx.link().callback(Msg::StackResizeMove)}
                        onmouseup={ctx.link().callback(|_| Msg::StackResizeEnd)}
                        onmouseleave={ctx.link().callback(|_| Msg::StackResizeEnd)}
                    />
                }
            })
        };

        let mut docks = DockSide::ALL.into_iter().map(|side| {
            let stacks = self.docked_stacks(side, None);

            // Where a *new* stack would be stood up in this dock, if that is
            // what the drag is offering. A drop onto a box's tabs is the
            // box's own affair and is drawn by that box's strip; see
            // `render_tabs`.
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

            // A drop is resolved against the column as it will be once the
            // window being dragged has left it, and this is the column as it
            // *is*: the box has not moved and will not until the drop. So the
            // one is walked to find the place in the other, counting only the
            // boxes that would still be there. Drawing the mark at the offered
            // index directly puts it a place out for every box the drag is
            // being carried past in its own dock, which is a preview that
            // disagrees with the drop it is previewing.
            let carried = self.drag.map(|drag| drag.id);

            let mark = slots.map(|slot| {
                let mut remaining = slot;

                for (index, stack) in stacks.iter().enumerate() {
                    if remaining == 0 {
                        return index;
                    }

                    // A box that is nothing but the dragged window is a box
                    // that would not be there; one it is merely a tab of stays,
                    // and keeps its place.
                    if carried.is_some_and(|id| stack.len() == 1 && stack[0] == id) {
                        continue;
                    }

                    remaining -= 1;
                }

                stacks.len()
            });

            // The column as the drop would leave it, region and all; see
            // `shares_around_drop`.
            let (shares, region) = self.shares_around_drop(&stacks, mark);

            // A dock divides its height between the boxes in it. A centre
            // holding one thing is given no share at all and lets it take the
            // room, which is what the centre is *for*, but a centre that has
            // been divided is a column like any other — and the region being
            // previewed is one of the things dividing it.
            let divided =
                side != DockSide::Center || stacks.len() + usize::from(region.is_some()) > 1;

            let region = region.map(|share| {
                html! {
                    <div
                        key="drop-region"
                        class="window-dock-drop-region"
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

                // The divider between this stack and the next. Between them
                // rather than under each, because what it moves is the seam
                // the two share: a handle belonging to one of them would be
                // two handles over one boundary, disagreeing about which way
                // is bigger.
                if index + 1 < stacks.len() {
                    nodes.push(html! {
                        <div
                            key={format!("seam-{index}")}
                            class={classes!(
                                "window-stack-seam",
                                self.stack_resize
                                    .is_some_and(|resize| {
                                        resize.side == side && resize.index == index
                                    })
                                    .then_some("window-stack-seam-active"),
                            )}
                            title={self.l10n.text("window-resize-stack")}
                            // And the same on the seam between two boxes; see
                            // the dock's own handle.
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

            // The dock the window is being dragged out of keeps its room for
            // the length of the drag. It usually has it anyway (the box is
            // still standing in it, since a drag moves nothing until it is
            // dropped), but a *maximized* box is drawn over the workspace
            // rather than in the dock it belongs to, so dragging one out of an
            // otherwise empty dock would collapse the dock under the gesture.
            //
            // `dock_target_at` asks the same question of the same method, so
            // a dock standing here is a dock that can be aimed at over the
            // whole of what is standing.
            let reserved = !occupied && self.dock_reserved(side);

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
                    // No ring around the dock itself. What a drop is offering is
                    // said by the region standing where the window would land,
                    // or by the titlebar it would join; an outline around the
                    // whole side on top of that is a second answer to a question
                    // already answered, and the vaguer of the two.
                    <div class={classes!("window-dock", side.class())} style={style}>
                        { for nodes }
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
        // it drags is the *seam*, and a seam is the workspace's: the same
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
                        // The second press evens the dock up again. Counted off
                        // the press for the titlebar's reason: this one starts a
                        // resize, and the catcher that goes with one takes the
                        // release, so there is no `dblclick` to wait for.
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

        // What the drag is carrying. A box is left exactly where it is for the
        // whole gesture, so without this there is nothing on screen following
        // the pointer to say what a drop would put down. A floating box being
        // carried by its titlebar *is* what follows the pointer, and a second
        // picture of it would be one too many, but a tab pulled off one is a
        // window the box has not given up yet, and the box stays where it is.
        let ghost = self
            .drag
            .filter(|drag| {
                drag.moved && !(self.ui(drag.id).floating && drag.from == DragFrom::Titlebar)
            })
            .and_then(|drag| Some((drag, self.kind(drag.id)?)))
            .map(|(drag, kind)| {
                html! {
                    <div
                        class="window-ghost"
                        style={format!("left: {}px; top: {}px;", drag.x, drag.y)}
                    >
                        {self.window_icon(kind)}
                        <span class="tab-text">{self.window_title(kind)}</span>
                    </div>
                }
            });

        html! {
            <div class="workspace-row" ref={self.row_ref.clone()}>
                { left }
                // The centre is a region rather than a dock that comes and goes.
                // Both sides are a fixed share of the row, so with nothing
                // holding the middle open the right dock has nothing pushing it
                // right and slides across the screen, which happens exactly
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
                { ghost }
                { catcher }
                { self.window_menu(ctx) }
            </div>
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashMap};

    use api::{
        BusId, ChainHost, Direction, GlobalId, GraphLinkId, PluginId, PortId, SessionId, ValueExt,
    };

    use super::{
        Attack, ConfigTarget, DEFAULT_DOCK_PERCENT, DecodedLayout, DockSide, DspView, FIRST_VIEW,
        GraphFilter, Opened, Release, ResizeEdges, RoutingFilter, RulesFilter, Section,
        SettingsTab, SurfaceId, WINDOW_VERSION, WinUi, Window, WindowKind, bring_to_front,
        centered, contained, decode_dock, decode_layout, decode_window, dock_insertion_index,
        dock_window_at, encode_dock, encode_layout, encode_window, order_in_stack, resized,
        resized_dock, resized_stack, sort_for_render, stack_shares,
    };

    /// A stored payload, as the column holds it. Written out as JSON in these
    /// tests because that is what livemix left behind and what this has to go on
    /// reading — a value built in Rust would only ever test this build against
    /// itself.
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
        decode_window(&encode_window(window).unwrap()).unwrap()
    }

    /// A graph window filtered to one port shows something different from one
    /// showing the whole of that side, so the port it is narrowed to has to
    /// survive its row; otherwise a workspace holding both restores two copies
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

    /// **Every keyed row a raw window can be aimed at survives its row.**
    ///
    /// The aim is stored as the [`api::RawTarget`] itself rather than as a
    /// shape of this file's own, which is what the two aims beside it get — so
    /// this is where that decision is held to account. Every variant, because
    /// what a round trip can lose is one of them: an enum whose every field is
    /// skipped is a shape musli has been known to read off the end of, and a
    /// pair of identifiers is the case a single-field variant does not cover.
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

    /// Which part of the graph a routing window shows, and which mixer a mix
    /// window shows: both are what the window *is showing* rather than what it
    /// is, and both have to come back whole. A filter read back wrong is a
    /// window showing somebody else's routes.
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
            WindowKind::Inspector,
            WindowKind::Rules(RulesFilter::All),
            WindowKind::Rules(RulesFilter::Port(PortId::new(3))),
            // The narrower of the two, and the one a row carrying both has to
            // answer with: a window opened on one rule and restored on its
            // port's whole list is a window that lost what it was opened for.
            WindowKind::Rules(RulesFilter::Link(GraphLinkId::new(5))),
            WindowKind::Routing(RoutingFilter {
                from: PortId::new(1),
                to: PortId::new(2),
                bus: Some(BusId::new(3)),
                effect: None,
            }),
            // The effect a routing window can be narrowed to, which is the
            // window the sidechain grids became.
            WindowKind::Routing(RoutingFilter::effect(
                ChainHost::Bus { id: BusId::new(2) },
                PluginId::new(21),
            )),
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
        // Whether anybody put this window where it is. A row that lost it is a
        // panel that goes back to the tabs it opens in the next time it is
        // opened, having been dragged out of them on purpose.
        assert!(stored.ui.arranged);
        assert_eq!(stored.ui.dock, DockSide::Left);
        // Which box this window takes its turn in, and how much of the side that
        // box has. Both are what makes a stack a stack rather than a panel with
        // a height, so a row that lost either would come back as a column of
        // windows nobody grouped.
        assert_eq!(stored.ui.region, Some(api::RegionId::new(0x2a)));
        assert_eq!(stored.ui.share, Some(42.0));
        assert_eq!(stored.ui.dock_order, 4);
        assert_eq!(stored.ui.z, 8);
        assert_eq!(stored.ui.width, 600.0);
        assert_eq!(stored.ui.height, 400.0);
    }

    /// Everything a window is *aimed* at, which used to be fields of the layout
    /// on the grounds that there is one of each of those windows. There still
    /// is, but that is a rule the manager keeps by looking rather than a
    /// property of how they are stored, so each answer lives on the window it
    /// belongs to and is written when that window's row is.
    #[test]
    fn a_window_row_keeps_what_it_is_aimed_at() {
        let stored = roundtrip(&Window {
            kind: WindowKind::Settings,
            ui: WinUi {
                settings_tab: SettingsTab::Audio,
                config_target: Some(ConfigTarget::BusInput(BusId::new(3), PortId::new(9))),
                session_target: Some(SessionId::new(7)),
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

        assert_eq!(stored.ui.settings_tab, SettingsTab::Audio);
        assert_eq!(
            stored.ui.config_target,
            Some(ConfigTarget::BusInput(BusId::new(3), PortId::new(9)))
        );
        assert_eq!(stored.ui.session_target, Some(SessionId::new(7)));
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
            ..window()
        };

        let payload = encode_window(&Window {
            kind: WindowKind::Inspector,
            ui: ui.clone(),
            open: true,
        })
        .unwrap();

        let json = payload.to_json().unwrap();

        assert!(
            json.contains("\"toggled\":[7,42]"),
            "a global is written as anything but the number it prints as: {json}"
        );

        let stored = decode_window(&payload).unwrap();
        assert_eq!(stored.ui.toggled, ui.toggled);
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
            },
        ]);

        let payload = encode_window(&Window {
            kind: WindowKind::Routing(RoutingFilter::default()),
            ui: WinUi {
                routing_open: open.clone(),
                ..window()
            },
            open: true,
        })
        .unwrap();

        // Written as what it is rather than as a pair of numbers: a row naming
        // `bus` and the identifier it prints as is one that can be read against
        // the desk it describes.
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
        let payload = encode_window(&Window {
            kind: WindowKind::Settings,
            ui: window(),
            open: true,
        })
        .unwrap();

        assert!(decode_window(&payload).is_some());

        // Against whatever the current version is, rather than against the `1`
        // it happened to be when this was written: pinning the number meant the
        // substitution quietly stopped substituting the day `WINDOW_VERSION`
        // moved, and the test went on passing while checking nothing.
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

        // Nothing usable is the shipped share rather than a refusal: one dock
        // read wrongly is not a reason to give up the arrangement around it.
        assert_eq!(
            decode_dock(DockSide::Left, &encode_dock(f64::NAN).unwrap()),
            Some(super::DEFAULT_DOCK_PERCENT)
        );
        assert_eq!(decode_dock(DockSide::Left, &stored("\"wide\"")), None);
    }

    /// A dock width stored in pixels would read as a percentage, and a `600`
    /// read that way is the whole screen. Version 6 is a different shape again:
    /// it no longer holds the windows at all, so an older payload describes an
    /// arrangement that is not stored in one place any more.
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
            WindowKind::Graph(GraphFilter::side(Direction::Input)),
            WindowKind::Tracks,
        ] {
            assert!(!id.default_ui().floating);
        }
    }

    /// The centre is for whatever wants the whole of the room: the surface, the
    /// wide matrices that are read across, and the rules, which are lines read
    /// whole. Everything else is a panel beside it.
    ///
    /// None of them opens with a height or a share of one. A window fills the
    /// box it is in and the boxes divide the side equally, so what a panel is
    /// given is decided by how many boxes are down that side rather than by
    /// anything the panel asked for.
    #[test]
    fn the_centre_takes_the_surface_and_the_matrices() {
        for id in [
            WindowKind::Mix(FIRST_VIEW),
            WindowKind::Surface(SurfaceId::new(1)),
            WindowKind::Routing(RoutingFilter::default()),
            WindowKind::Rules(RulesFilter::All),
            // A ruler is only readable if the whole of it is on screen at once.
            WindowKind::Tracks,
        ] {
            assert_eq!(id.default_ui().dock, DockSide::Center);
        }

        // The two sides of the graph are the one exception, and they are one
        // exception rather than two: the patchbay reads across the workspace in
        // the direction the signal travels, with the surface in the middle of
        // it. So the inputs open left and the outputs right, and neither is in
        // the centre with the things that are read across.
        assert_eq!(
            WindowKind::Graph(GraphFilter::side(Direction::Input))
                .default_ui()
                .dock,
            DockSide::Left,
        );

        assert_eq!(
            WindowKind::Graph(GraphFilter::side(Direction::Output))
                .default_ui()
                .dock,
            DockSide::Right,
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

    /// Every key in the payload is kebab-case, which is the one thing about it
    /// that cannot be seen from the types: `musli` is spelling these, and a
    /// field added without the rename on the container would go out in Rust's
    /// spelling and be read back by nothing.
    #[test]
    fn a_stored_window_spells_its_keys_in_kebab_case() {
        // Every field asserted on below is moved off its default, because one at
        // its default is deliberately not written at all, so a window built any
        // other way would be asserting that keys nobody stored are spelled
        // correctly.
        let payload = encode_window(&Window {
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
        })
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
    /// dock on a narrower screen without anything having to be recalculated.
    ///
    /// **And a drag that has not moved moves nothing**, at any screen size. The
    /// pixel floor used to win here: on an 800px screen it demanded forty per
    /// cent of the whole width, so pressing the handle without dragging it
    /// widened the dock — and, on a laptop, moved the handle out from under the
    /// second press of a double-click. A floor that forbids the share the dock
    /// ships at is a floor that is wrong; see `resized_dock`.
    #[test]
    fn a_stored_share_survives_a_resize_and_a_press_that_never_moved() {
        assert_eq!(resized_dock(DockSide::Right, 30.0, 0.0, 1920.0), 30.0);
        assert_eq!(resized_dock(DockSide::Right, 30.0, 0.0, 1280.0), 30.0);
        assert_eq!(resized_dock(DockSide::Right, 30.0, 0.0, 800.0), 30.0);

        // The share it ships at is reachable by hand on every screen, which is
        // the whole of what the floor gives up here.
        assert_eq!(
            resized_dock(DockSide::Right, 30.0, 1920.0, 1280.0),
            DEFAULT_DOCK_PERCENT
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

        // One dragged to 70 leaves 30 for the other, and the two of them still
        // add up to the dock: a column that adds up to less has a gap at the
        // bottom which is not a box and cannot be dropped into.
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

        // Dragged past what the box below it can give up, which is where the
        // divider stops rather than the box inverting.
        let (above, below) = resized_stack(&shares, 0, 10_000.0, 1080.0).unwrap();
        assert_eq!(above, 100.0 - super::MIN_STACK_PERCENT);
        assert_eq!(below, super::MIN_STACK_PERCENT);

        // The seam below the last box is not a seam.
        assert_eq!(resized_stack(&shares, 1, 10.0, 1080.0), None);
    }

    /// A floating window is placed against the viewport, and its titlebar is the
    /// only thing that can move it, so one left off the edge by a resize is not
    /// merely hidden: it can never be reached again.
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
    /// for, but never over a size that was set by hand.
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
    /// everything it was pulled off, including the surface it would be aimed
    /// back at, and reads as nothing having happened.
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

    /// One number runs across the whole dock, so a box holding two tabs above a
    /// box holding one numbers them 0, 1, 2: the boxes are ordered by the first
    /// number in each and the tabs by their own. A window joining the first box
    /// therefore renumbers the box below it, which is what keeps that readable.
    #[test]
    fn a_window_joining_a_box_renumbers_the_dock_around_it() {
        let first = api::WindowId::new(1);
        let joining = api::WindowId::new(2);
        let below = api::WindowId::new(3);

        let mut windows = HashMap::from([
            placed(1, WindowKind::Rta, WinUi { ..window() }),
            placed(
                2,
                WindowKind::Plugins(ChainHost::Port { id: PortId::new(7) }),
                WinUi { ..window() },
            ),
            placed(
                3,
                WindowKind::Plugins(ChainHost::Port { id: PortId::new(8) }),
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
                WindowKind::Plugins(ChainHost::Port { id: PortId::new(7) }),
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
            vec![vec![first], vec![last]],
            &[inserted],
            1,
        );

        assert_eq!(windows[&first].ui.dock_order, 0);
        assert_eq!(windows[&inserted].ui.dock_order, 1);
        assert_eq!(windows[&last].ui.dock_order, 2);
        assert!(!windows[&inserted].ui.floating);
        // A box of its own: this is the drop that lands *between* boxes, and it
        // is how a window is taken back out of a group it was a tab of.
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
