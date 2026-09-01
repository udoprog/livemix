//! A small window manager for the app's workspace, modelled on the X32's
//! on-screen display area.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::rc::Rc;

use api::{
    BusId, ChainHost, Direction, GlobalId, GraphLinkId, PluginId, PortId, SampleTarget, SessionId,
    Signal, ValueExt,
};
use musli::{Decode, Encode};
use musli_web::web03::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{HtmlElement, MouseEvent};
use yew::prelude::*;

use crate::components::controllers;
use crate::components::{
    AnalyzerConfig, Attack, Config, ConfigTarget, Confirm, Controllers, Dsp, DspView, FIRST_VIEW,
    Feeding, Flow, Inspector, Logs, MeterConfig, MidiMappingConfig, MidiMappings, MidiMonitor, Mix,
    MixView, MixViewId, Plugins, PluginsMode, Raw, Release, Routing, Rta, RtaView, Rules, Section,
    SessionConfig, Settings, SettingsTab, StripKey, Surface, SurfaceId, SurfaceView, Tracks, Wired,
    nodes,
};
use crate::error::{Error, ErrorSink, Message};
use crate::l10n::{L10n, args};
use crate::state::{Change, Global, Listener};
use crate::stored::is_default;
use crate::theme::ThemeConfig;
use crate::ui::ContextMenu;

/// Identifies a managed window. Add a variant here (plus its presence rule and
/// content in [`WindowManager::view`]) to host another panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum WindowKind {
    Mix(MixViewId),
    Surface(SurfaceId),
    Tracks,
    Rta,
    Plugins(ChainHost),
    Plugin(ChainHost, PluginId),
    Routing(RoutingFilter),
    Settings,
    Inspector,
    Rules(RulesFilter),
    Config,
    Raw(api::RawTarget),
    Dsp,
    Logs,
    Midi(Option<api::ControllerId>),
    MidiMapping(api::MidiBindingId),
    MidiMonitor(Option<api::MidiSubject>),
    Controllers(Option<api::ControllerId>),
    Session,
}

/// **What one axis of the routing matrix is narrowed to.**
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum RoutingEnd {
    #[default]
    All,
    Port(PortId),
    Bus(BusId),
    Device(GlobalId),
}

impl RoutingEnd {
    /// One of this desk's ports, or the whole axis where the id names none: an
    /// empty id already reads as *every* port wherever one is kept, so a
    /// narrowing to nothing is no narrowing rather than a narrowing to a port
    /// that cannot be found.
    pub(crate) fn port(id: PortId) -> Self {
        match id.is_empty() {
            true => Self::All,
            false => Self::Port(id),
        }
    }

    /// Whether the axis is whole.
    pub(crate) fn is_all(self) -> bool {
        matches!(self, Self::All)
    }

    /// Whether a run standing for `run` is drawn on an axis narrowed this way:
    /// everything while the axis is whole, and otherwise the one thing it names.
    pub(crate) fn allows(self, run: Self) -> bool {
        self.is_all() || self == run
    }

    /// Whether the chain `host` runs is drawn, which is what decides whether an
    /// effect on it has a run to stand in.
    pub(crate) fn allows_host(self, host: ChainHost) -> bool {
        self.allows(match host {
            ChainHost::Port { id } => Self::Port(id),
            ChainHost::Bus { id } => Self::Bus(id),
        })
    }

    /// The port this names, empty where it names anything else. Empty is what
    /// reads as *any* port everywhere this is asked, so the two answers are one
    /// value rather than an `Option` every caller unwraps the same way.
    pub(crate) fn to_port(self) -> PortId {
        match self {
            Self::Port(id) => id,
            _ => PortId::default(),
        }
    }

    /// The bus this names, if it names one.
    pub(crate) fn to_bus(self) -> Option<BusId> {
        match self {
            Self::Bus(id) => Some(id),
            _ => None,
        }
    }

    /// A token back, dropping a narrowing whose id no longer parses: the rest
    /// of the arrangement is worth more than one window's filter.
    fn parse(token: &str) -> Self {
        if let Some(id) = token.strip_prefix("bus:") {
            return id.parse().ok().map(Self::Bus).unwrap_or_default();
        }

        if let Some(id) = token.strip_prefix("node:") {
            return id.parse().ok().map(Self::Device).unwrap_or_default();
        }

        token.parse().ok().map(Self::port).unwrap_or_default()
    }
}

impl fmt::Display for RoutingEnd {
    /// The token a stored filter keeps and a window is keyed by. **A bare id is
    /// a port**, which is the only thing an axis could name back when this was
    /// two `PortId`s, so everything stored then still reads; see
    /// [`StoredFilter`].
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::All => Ok(()),
            Self::Port(id) => write!(f, "{id}"),
            Self::Bus(id) => write!(f, "bus:{id}"),
            Self::Device(id) => write!(f, "node:{id}"),
        }
    }
}

/// Which part of the graph the routing window is showing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct RoutingFilter {
    pub(crate) from: RoutingEnd,
    pub(crate) to: RoutingEnd,
    pub(crate) effect: Option<(ChainHost, PluginId)>,
    pub(crate) seed: Option<RoutingKinds>,
}

/// Which side of the routing matrix a filter is about: what runs down the left,
/// or what runs across the top.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) enum RoutingAxis {
    From,
    To,
}

impl RoutingAxis {
    /// The other one, which is where a press that pins one end on this axis
    /// leaves what that end can be wired to.
    pub(crate) fn opposite(self) -> Self {
        match self {
            RoutingAxis::From => RoutingAxis::To,
            RoutingAxis::To => RoutingAxis::From,
        }
    }

    /// What a browser test finds one axis's cells by.
    pub(crate) fn test(self) -> &'static str {
        match self {
            RoutingAxis::From => "from",
            RoutingAxis::To => "to",
        }
    }

    /// The side of this desk the axis stands on.
    pub(crate) fn desk(self) -> api::Direction {
        match self {
            RoutingAxis::From => api::Direction::Input,
            RoutingAxis::To => api::Direction::Output,
        }
    }

    /// The side of the machine the axis meets, which is the side of the desk it
    /// is not.
    pub(crate) fn machine(self) -> api::Direction {
        self.desk().opposite()
    }
}

/// One of the things a route has an end on, which is what the filter bar over a
/// routing window names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum RoutingKind {
    Ports(api::Direction),
    Buses,
    Control(api::Direction),
    Devices,
}

impl RoutingKind {
    /// All of them, in the order the bar names them, which is the order a route
    /// runs in: in from the machine, out of an input, through a bus, into an
    /// output and back out to the machine — and then the one that is no part of
    /// that run at all.
    pub(crate) const ALL: [Self; 6] = [
        Self::Devices,
        Self::Ports(api::Direction::Input),
        Self::Buses,
        Self::Ports(api::Direction::Output),
        Self::Control(api::Direction::Input),
        Self::Control(api::Direction::Output),
    ];

    /// What this is called on the bar. A port is named by the direction it runs
    /// in and not by the side it is on — both directions stand on both axes now,
    /// so the side no longer answers it — where a bus is the same word either
    /// way.
    pub(crate) fn key(self, axis: RoutingAxis) -> &'static str {
        match (axis, self) {
            (_, RoutingKind::Ports(api::Direction::Input)) => "routing-show-inputs",
            (_, RoutingKind::Ports(api::Direction::Output)) => "routing-show-outputs",
            (_, RoutingKind::Buses) => "routing-show-buses",
            (_, RoutingKind::Control(api::Direction::Input)) => "routing-show-control",
            (_, RoutingKind::Control(api::Direction::Output)) => "routing-show-feedback",
            (RoutingAxis::From, RoutingKind::Devices) => "routing-show-sources",
            (RoutingAxis::To, RoutingKind::Devices) => "routing-show-sinks",
        }
    }

    /// The same word cut to what fits beside the glyph. A filter stands in the
    /// block of channel names and no wider, which is a column narrow enough that
    /// *Feedbacks* alone would set its width; the whole word is on the `title`.
    pub(crate) fn short_key(self, axis: RoutingAxis) -> &'static str {
        match (axis, self) {
            (_, RoutingKind::Ports(api::Direction::Input)) => "routing-show-inputs-short",
            (_, RoutingKind::Ports(api::Direction::Output)) => "routing-show-outputs-short",
            (_, RoutingKind::Buses) => "routing-show-buses-short",
            (_, RoutingKind::Control(api::Direction::Input)) => "routing-show-control-short",
            (_, RoutingKind::Control(api::Direction::Output)) => "routing-show-feedback-short",
            (_, RoutingKind::Devices) => "routing-show-devices-short",
        }
    }

    /// The glyph it is drawn as, which is what a filter is read by: a run of
    /// them stands against the axis it narrows, each with its abbreviation
    /// beside it and the whole word on the `title`.
    pub(crate) fn icon(self) -> &'static str {
        match self {
            RoutingKind::Ports(api::Direction::Input) => "arrow-right-end-on-rectangle",
            RoutingKind::Ports(api::Direction::Output) => "arrow-right-start-on-rectangle",
            RoutingKind::Buses => "rectangle-stack",
            RoutingKind::Control(_) => "adjustments-horizontal",
            RoutingKind::Devices => "cpu-chip",
        }
    }

    /// What a browser test finds it by. Named after the side and the kind rather
    /// than after the word on it, since a bus wears the same word on both sides.
    pub(crate) fn test(self, axis: RoutingAxis) -> &'static str {
        match (axis, self) {
            (RoutingAxis::From, RoutingKind::Ports(api::Direction::Input)) => "routing-from-inputs",
            (RoutingAxis::From, RoutingKind::Ports(api::Direction::Output)) => {
                "routing-from-outputs"
            }
            (RoutingAxis::From, RoutingKind::Buses) => "routing-from-buses",
            (RoutingAxis::From, RoutingKind::Control(api::Direction::Input)) => {
                "routing-from-control"
            }
            (RoutingAxis::From, RoutingKind::Control(api::Direction::Output)) => {
                "routing-from-feedback"
            }
            (RoutingAxis::To, RoutingKind::Ports(api::Direction::Input)) => "routing-to-inputs",
            (RoutingAxis::To, RoutingKind::Ports(api::Direction::Output)) => "routing-to-outputs",
            (RoutingAxis::To, RoutingKind::Buses) => "routing-to-buses",
            (RoutingAxis::To, RoutingKind::Control(api::Direction::Input)) => "routing-to-control",
            (RoutingAxis::To, RoutingKind::Control(api::Direction::Output)) => {
                "routing-to-feedback"
            }
            (RoutingAxis::From, RoutingKind::Devices) => "routing-from-devices",
            (RoutingAxis::To, RoutingKind::Devices) => "routing-to-devices",
        }
    }
}

/// **One of the two kinds of signal a line carries**, which is a different
/// question from what kind of *thing* it is and so a run of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum RoutingSignal {
    Audio,
    Midi,
}

impl RoutingSignal {
    /// Both, in the order the run draws them.
    pub(crate) const ALL: [Self; 2] = [Self::Audio, Self::Midi];

    /// Whether a line carrying this signal is one the filter is showing.
    pub(crate) fn of(signal: Signal) -> Self {
        match signal {
            Signal::Midi => Self::Midi,
            _ => Self::Audio,
        }
    }

    /// The word on the `title`. The patchbay's own, because it is the same
    /// question asked of the same things — two vocabularies for one filter is
    /// the drift the merge is undoing.
    pub(crate) fn key(self) -> &'static str {
        match self {
            RoutingSignal::Audio => "graph-signals-audio",
            RoutingSignal::Midi => "graph-signals-midi",
        }
    }

    /// The word beside the glyph, cut to what fits a column of names.
    pub(crate) fn short_key(self) -> &'static str {
        match self {
            RoutingSignal::Audio => "graph-signals-audio-short",
            RoutingSignal::Midi => "graph-signals-midi-short",
        }
    }

    /// MIDI wears the note a MIDI channel wears on the mixer, so one kind of
    /// signal is one glyph everywhere.
    pub(crate) fn icon(self) -> &'static str {
        match self {
            RoutingSignal::Audio => "speaker-wave",
            RoutingSignal::Midi => "musical-note",
        }
    }

    /// What a browser test finds this toggle by. Scoped by axis, since the same
    /// signal is filtered on each side on its own.
    pub(crate) fn test(self, axis: RoutingAxis) -> &'static str {
        match (axis, self) {
            (RoutingAxis::From, RoutingSignal::Audio) => "routing-from-audio",
            (RoutingAxis::From, RoutingSignal::Midi) => "routing-from-midi",
            (RoutingAxis::To, RoutingSignal::Audio) => "routing-to-audio",
            (RoutingAxis::To, RoutingSignal::Midi) => "routing-to-midi",
        }
    }
}

/// What one side of a routing window is drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) struct RoutingSide {
    #[musli(default = shown)]
    pub(crate) ports: bool,
    #[musli(default = shown)]
    pub(crate) facing: bool,
    #[musli(default = shown)]
    pub(crate) buses: bool,
    #[musli(default = shown)]
    pub(crate) control: bool,
    #[musli(default = shown)]
    pub(crate) control_facing: bool,
    #[musli(default = shown)]
    pub(crate) devices: bool,
    #[musli(default = shown)]
    pub(crate) audio: bool,
    #[musli(default = shown)]
    pub(crate) midi: bool,
}

/// See [`RoutingSide`]: what a kind nobody has stored an answer for is.
fn shown() -> bool {
    true
}

impl RoutingSide {
    /// **A port switch is stored as the side of the axis it is**, not as the
    /// direction it names: the direction a switch means turns over between the
    /// axes, where "the lines this axis routes from" is the same thing on both
    /// and is what a side written before the far side had a switch answered.
    fn of(&mut self, kind: RoutingKind, axis: RoutingAxis) -> &mut bool {
        match kind {
            RoutingKind::Ports(direction) if direction == axis.desk() => &mut self.ports,
            RoutingKind::Ports(_) => &mut self.facing,
            RoutingKind::Buses => &mut self.buses,
            RoutingKind::Control(direction) if direction == axis.desk() => &mut self.control,
            RoutingKind::Control(_) => &mut self.control_facing,
            RoutingKind::Devices => &mut self.devices,
        }
    }

    fn signal(&mut self, signal: RoutingSignal) -> &mut bool {
        match signal {
            RoutingSignal::Audio => &mut self.audio,
            RoutingSignal::Midi => &mut self.midi,
        }
    }

    /// A side drawing nothing at all, which is what a seed is built up from.
    fn none() -> Self {
        Self {
            ports: false,
            facing: false,
            buses: false,
            control: false,
            control_facing: false,
            devices: false,
            audio: false,
            midi: false,
        }
    }
}

impl Default for RoutingSide {
    fn default() -> Self {
        Self {
            ports: true,
            facing: true,
            buses: true,
            control: true,
            control_facing: true,
            devices: true,
            audio: true,
            midi: true,
        }
    }
}

/// [`RoutingSide`] as it was written before the patchbay was folded into the
/// matrix, kept only so a test can produce a row of that vintage.
#[cfg(test)]
#[derive(Encode)]
#[musli(Text, name_all = "kebab-case")]
struct OldRoutingSide {
    ports: bool,
    buses: bool,
    control: bool,
}

/// Which kinds of thing a routing window is showing the routes of, a side at a
/// time.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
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

        let shown = side.of(kind, axis);
        *shown = !*shown;
        self
    }

    /// Whether this kind is being drawn on this side.
    pub(crate) fn shows(self, axis: RoutingAxis, kind: RoutingKind) -> bool {
        let mut side = self.side(axis);
        *side.of(kind, axis)
    }

    /// The same set with one signal on one side turned the other way.
    pub(crate) fn toggled_signal(mut self, axis: RoutingAxis, signal: RoutingSignal) -> Self {
        let side = match axis {
            RoutingAxis::From => &mut self.from,
            RoutingAxis::To => &mut self.to,
        };

        let shown = side.signal(signal);
        *shown = !*shown;
        self
    }

    /// Whether a line carrying this signal is drawn on this side.
    pub(crate) fn carries(self, axis: RoutingAxis, signal: Signal) -> bool {
        let mut side = self.side(axis);
        *side.signal(RoutingSignal::of(signal))
    }

    /// **Nothing drawn on either axis**, which is what a seed is built up from:
    /// a press says what it wants to see and everything it does not name is
    /// off. See [`RoutingFilter::seed`].
    pub(crate) fn none() -> Self {
        Self {
            from: RoutingSide::none(),
            to: RoutingSide::none(),
        }
    }

    /// The same set with one kind added to one axis.
    pub(crate) fn showing(mut self, axis: RoutingAxis, kind: RoutingKind) -> Self {
        let side = match axis {
            RoutingAxis::From => &mut self.from,
            RoutingAxis::To => &mut self.to,
        };

        *side.of(kind, axis) = true;
        self
    }

    /// The same set with one signal added to one axis. It decides the devices
    /// alone, so an axis showing no devices is left with neither signal on
    /// rather than being handed one it has nothing to narrow; see
    /// [`RoutingSignal`].
    pub(crate) fn carrying(mut self, axis: RoutingAxis, signal: RoutingSignal) -> Self {
        let side = match axis {
            RoutingAxis::From => &mut self.from,
            RoutingAxis::To => &mut self.to,
        };

        *side.signal(signal) = true;
        self
    }
}

/// Part of one channel's group in a routing window that can be opened out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) enum Opened {
    Channels { host: ChainHost },
    Effects { host: ChainHost, axis: RoutingAxis },
    Node { id: GlobalId },
}

impl Opened {
    /// The glyph the press wears and the sentence on it.
    pub(crate) fn look(self, open: bool) -> (&'static str, &'static str) {
        match (self, open) {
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
        let end = RoutingEnd::port(port_id);

        match direction {
            Direction::Input => Self {
                from: end,
                ..Self::default()
            },
            Direction::Output => Self {
                to: end,
                ..Self::default()
            },
        }
    }

    /// The same filter with one axis narrowed differently, which is what a
    /// press on that axis's head makes: the other axis is left exactly as it
    /// was found.
    pub(crate) fn with_end(self, axis: RoutingAxis, end: RoutingEnd) -> Self {
        match axis {
            RoutingAxis::From => Self { from: end, ..self },
            RoutingAxis::To => Self { to: end, ..self },
        }
    }

    /// **The view a press asking where one end of the desk is wired opens**:
    /// that end pinned on the axis it stands on, and across from it only the
    /// kinds it could be wired to.
    pub(crate) fn wiring(
        axis: RoutingAxis,
        end: RoutingEnd,
        pinned: RoutingKind,
        facing: &[RoutingKind],
        carrying: Option<RoutingSignal>,
    ) -> Self {
        let mut seed = RoutingKinds::none().showing(axis, pinned);

        for &kind in facing {
            seed = seed.showing(axis.opposite(), kind);
        }

        if let Some(signal) = carrying {
            seed = seed.carrying(axis.opposite(), signal);
        }

        Self {
            seed: Some(seed),
            ..Self::default()
        }
        .with_end(axis, end)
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

/// **The glyph a side of the desk is known by**, wherever one is named away
/// from the matrix: a run of strips in the mixer's own view, and the arrow on a
/// rule saying which way it reaches.
pub(crate) fn direction_icon(direction: Direction) -> &'static str {
    RoutingKind::Ports(direction).icon()
}

/// Which links a rules window is showing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum RulesFilter {
    #[default]
    All,
    Port(PortId),
    Link(GraphLinkId),
    Device(GlobalId),
}

impl RulesFilter {
    /// The rules on one port, or every rule there is where the port names none.
    pub(crate) fn port(port: PortId) -> Self {
        if port.is_empty() {
            Self::All
        } else {
            Self::Port(port)
        }
    }
}

/// What one keyed row is called, for the raw window's title.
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

    /// The order a drag is offered them in. The sides are asked first, so where a
    /// side's strip meets the centre's edge band the side wins.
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

impl fmt::Display for DockSide {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DockSide::Left => write!(f, "left"),
            DockSide::Center => write!(f, "center"),
            DockSide::Right => write!(f, "right"),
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
const LAYOUT_VERSION: u32 = 6;

/// Bumped when one window's stored row would be read wrongly. It is versioned
/// separately from the workspace holding it, because the two are separate rows
/// now and a change to one is not a change to the other.
const WINDOW_VERSION: u32 = 2;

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
    Retarget(WindowKind),
}

/// What the inspector was asked to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Inspecting {
    Object(GlobalId),
    Rule(Rc<str>),
}

/// Which of the deliberately-opened windows are open, and how to open one.
#[derive(Clone, PartialEq)]
pub(crate) struct OpenWindows {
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

    /// Open the window for a host, or close it if it is already open.
    #[inline]
    pub(crate) fn toggle(&self, host: ChainHost) {
        self.toggle_window(WindowKind::Plugins(host));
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
    pub(crate) fn is_open(&self, host: ChainHost) -> bool {
        self.open.contains(&WindowKind::Plugins(host))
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
            WindowKind::Routing(_) => (1024.0, 640.0),
            WindowKind::Rules(_) => (640.0, 640.0),
            WindowKind::Inspector => (560.0, 720.0),
            WindowKind::Logs => (896.0, 560.0),
            WindowKind::Midi(..) => (896.0, 480.0),
            WindowKind::MidiMapping(_) => (480.0, 640.0),
            WindowKind::MidiMonitor(..) => (896.0, 640.0),
            WindowKind::Controllers(..) => (720.0, 560.0),
            WindowKind::Raw(_) => (672.0, 720.0),
            WindowKind::Rta => (672.0, 608.0),
            WindowKind::Tracks => (1024.0, 480.0),
            WindowKind::Plugins(_) => (272.0, 608.0),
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
            WindowKind::Rules(RulesFilter::Device(node)) => {
                AttrValue::from(format!("rules:device:{node}"))
            }
            WindowKind::Inspector => AttrValue::Static("inspector"),
            WindowKind::Logs => AttrValue::Static("logs"),
            WindowKind::Midi(..) => AttrValue::Static("midi"),
            WindowKind::MidiMapping(id) => AttrValue::from(format!("midi-mapping:{id}")),
            WindowKind::MidiMonitor(..) => AttrValue::Static("midi-monitor"),
            WindowKind::Controllers(..) => AttrValue::Static("controllers"),
            WindowKind::Raw(target) => AttrValue::from(format!("raw:{}", raw_token(target))),
            WindowKind::Dsp => AttrValue::Static("dsp"),
            WindowKind::Routing(filter) => {
                AttrValue::from(format!("routing:{}:{}", filter.from, filter.to))
            }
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
            WindowKind::Surface(_) => "squares-2x2",
            WindowKind::Rta => "chart-bar",
            WindowKind::Tracks => "film",
            WindowKind::Config => "adjustments-vertical",
            WindowKind::Dsp => "cpu-chip",
            WindowKind::Session => "identification",
            WindowKind::Rules(_) => "bolt",
            WindowKind::Inspector => "list-bullet",
            WindowKind::Logs => "document-text",
            WindowKind::Midi(..) => "musical-note",
            WindowKind::MidiMapping(_) => "adjustments-horizontal",
            WindowKind::MidiMonitor(..) => "signal",
            WindowKind::Controllers(..) => "adjustments-horizontal",
            WindowKind::Raw(_) => "circle-stack",
            WindowKind::Plugins(_) | WindowKind::Plugin(..) => "puzzle-piece",
            WindowKind::Routing(_) => "arrows-right-left",
            WindowKind::Settings => "cog-6-tooth",
        }
    }

    /// Whether the window offers a close button. All of them do.
    fn closable(self) -> bool {
        true
    }

    /// The title shown in the window's titlebar.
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
            WindowKind::Midi(..) => l10n.text("window-midi"),
            WindowKind::MidiMapping(_) => l10n.text("window-midi-mapping"),
            WindowKind::MidiMonitor(..) => l10n.text("window-midi-monitor"),
            WindowKind::Controllers(..) => l10n.text("window-controllers"),
            WindowKind::Raw(target) => match raw_subject(target, global, l10n) {
                Some(name) => AttrValue::from(l10n.msg("window-raw-of", &args([("name", name)]))),
                None => l10n.text("window-raw"),
            },
            WindowKind::Rules(rules) => {
                let (key, port) = match rules {
                    RulesFilter::All => return l10n.text("window-rules"),
                    RulesFilter::Port(port) => ("window-rules-port", port),
                    RulesFilter::Device(node) => {
                        let nodes = global.graph_nodes().borrow();

                        let Some(name) = nodes.get(&node).and_then(|node| node.name()) else {
                            return l10n.text("window-rules");
                        };

                        return AttrValue::from(
                            l10n.msg("window-rules-device", &args([("name", name)])),
                        );
                    }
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
            WindowKind::Routing(filter) => {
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

                if let Some(bus_id) = filter.from.to_bus().or_else(|| filter.to.to_bus()) {
                    let buses = global.buses().borrow();
                    let name = buses.get(&bus_id).map(|b| b.name.as_str()).unwrap_or("?");

                    return AttrValue::from(
                        l10n.msg("window-routing-bus", &args([("name", name)])),
                    );
                }

                let port = [
                    (Direction::Input, filter.from.to_port()),
                    (Direction::Output, filter.to.to_port()),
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
    selected: Option<PluginId>,
    section: Option<Section>,
    toggled: BTreeSet<GlobalId>,
    settings_tab: SettingsTab,
    settings_device: Option<Rc<str>>,
    config_target: Option<ConfigTarget>,
    session_target: Option<SessionId>,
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
}

/// That this session has been arranged at all.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct StoredLayout {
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

#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
enum StoredWindowKind {
    Mix,
    Surface,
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
    Midi,
    MidiMapping,
    Raw,
    Logs,
    MidiMonitor,
    Controllers,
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
            seed: None,
        }
    }
}

/// One window, as stored under its own `window[0x…]` key.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct StoredWindow {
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
    selected: Option<String>,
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
                    RulesFilter::Device(_) => StoredWindowKind::Rules,
                    RulesFilter::Link(id) => {
                        link = Some(id.to_string());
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
            StoredWindowKind::Mix => WindowKind::Mix(
                self.view
                    .as_deref()
                    .and_then(|id| id.parse().ok())
                    .unwrap_or(FIRST_VIEW),
            ),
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
            StoredWindowKind::Rules => WindowKind::Rules(
                match self.link.and_then(|id| id.parse::<GraphLinkId>().ok()) {
                    Some(link) => RulesFilter::Link(link),
                    None => RulesFilter::port(
                        self.port.and_then(|id| id.parse().ok()).unwrap_or_default(),
                    ),
                },
            ),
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
            StoredWindowKind::PortPlugins => {
                let id = self.view?.parse().ok()?;
                WindowKind::Plugins(ChainHost::Port { id })
            }
            StoredWindowKind::BusPlugins => {
                let id = self.view?.parse().ok()?;
                WindowKind::Plugins(ChainHost::Bus { id })
            }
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
                    selected: self.selected.and_then(|plugin| plugin.parse().ok()),
                    section: self.section.map(StoredSection::into_section),
                    toggled: self.toggled.into_iter().map(GlobalId::new).collect(),
                    settings_tab: self.settings_tab,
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
#[derive(Debug, PartialEq)]
struct DecodedLayout {
    windows: HashMap<api::WindowId, Window>,
    dock_widths: [f64; 2],
}

impl DecodedLayout {
    /// The surface as it ships, for a machine that is what it is.
    fn shipped(satellite: bool) -> Self {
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

/// What a drag was taken hold of by, which is what the window hangs from while
/// it is being dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DragFrom {
    Titlebar,
    Tab,
}

/// An in-progress titlebar drag.
#[derive(Debug, Clone, Copy)]
struct Drag {
    id: api::WindowId,
    from: DragFrom,
    dx: f64,
    dy: f64,
    start_x: f64,
    start_y: f64,
    x: f64,
    y: f64,
    undock: bool,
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
#[derive(Debug, Clone)]
struct DragLayout {
    row: DragRect,
    hit: HashMap<Group, DragRect>,
    boxes: HashMap<Group, f64>,
    tabs: HashMap<api::WindowId, f64>,
}

/// What one row of the window menu acts on.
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
    start_percent: f64,
}

/// An in-progress drag of the divider between two stacks of a side dock.
#[derive(Debug, Clone, Copy)]
struct StackResize {
    side: DockSide,
    index: usize,
    start_y: f64,
    start_shares: (f64, f64),
}

/// What a drag in progress is being offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DockTarget {
    Tab { group: Group, index: usize },
    Stack { side: DockSide, index: usize },
    Stay,
}

impl DockTarget {
    /// Which dock this drop would put the window in, when that is a dock at all.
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
const SECONDARY_BUTTON: i16 = 2;

/// The share of the viewport a side dock has before anyone drags it. Explicit
/// rather than sized by content, which would move the first panel's edge every
/// time a second is opened.
const DEFAULT_DOCK_PERCENT: f64 = 20.0;

/// How far in from its edge the centre offers itself as a drop, and the floor
/// under a side dock's own strip. See [`DockSide::contains_pointer`].
const DOCK_EDGE: f64 = 36.0;

/// The least of a side dock one stack can be dragged down to.
const MIN_STACK_PERCENT: f64 = 8.0;

/// How far in from its edge a side dock that is holding nothing offers itself.
const EMPTY_DOCK_EDGE: f64 = 48.0;

/// The most of the viewport a window is given the first time it is popped out.
const FIRST_FLOAT_SHARE: f64 = 0.75;

#[inline]
fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value } else { fallback }
}

/// A side dock's share of the viewport after dragging its inner edge by `dx`.
fn resized_dock(side: DockSide, start_percent: f64, dx: f64, viewport_width: f64) -> f64 {
    let width = viewport_width.max(1.0);
    let maximum = ((width - MIN_MAIN_WIDTH) / width * 100.0).clamp(1.0, 100.0);

    let minimum = (MIN_DOCK_WIDTH / width * 100.0)
        .min(maximum)
        .min(DEFAULT_DOCK_PERCENT);

    let moved = match side {
        DockSide::Left => dx,
        DockSide::Center | DockSide::Right => -dx,
    };

    (start_percent + moved / width * 100.0).clamp(minimum, maximum)
}

/// How a side dock is divided between the stacks in it, as percentages in the
/// order they are drawn.
fn stack_shares(shares: &[Option<f64>]) -> Vec<f64> {
    if shares.is_empty() {
        return Vec::new();
    }

    let held = shares.iter().flatten().sum::<f64>();
    let free = shares.iter().filter(|share| share.is_none()).count();
    let each = if free > 0 {
        ((100.0 - held) / free as f64).max(MIN_STACK_PERCENT)
    } else {
        0.0
    };

    let resolved = shares
        .iter()
        .map(|share| share.unwrap_or(each))
        .collect::<Vec<_>>();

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
fn resized_stack(shares: &[f64], index: usize, dy: f64, height: f64) -> Option<(f64, f64)> {
    let (above, below) = (*shares.get(index)?, *shares.get(index + 1)?);
    let pair = above + below;
    let moved = dy / height.max(1.0) * 100.0;

    let low = MIN_STACK_PERCENT.min(pair / 2.0);
    let high = (pair - low).max(low);
    let above = (above + moved).clamp(low, high);

    Some((above, pair - above))
}

/// Bring a floating window back inside the viewport.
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
fn centered(mut ui: WinUi, hint: (f64, f64), viewport: (f64, f64)) -> WinUi {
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
fn derived_presence(kind: WindowKind) -> bool {
    matches!(kind, WindowKind::Rta)
}

/// Every window there is, by identifier. The manager's own map, and the shape
/// every helper below works on.
type Windows = HashMap<api::WindowId, Window>;

/// An identifier for a window that does not exist yet.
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Group {
    Alone(api::WindowId),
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
fn order_in_dock(
    windows: &mut Windows,
    side: DockSide,
    mut stacks: Vec<Vec<api::WindowId>>,
    carried: &[api::WindowId],
    index: usize,
) {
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

    let removed = stacks
        .iter()
        .take(stack)
        .filter(|stack| stack.is_empty())
        .count();

    stacks.retain(|stack| !stack.is_empty());

    let Some(target) = stacks.get_mut(stack.saturating_sub(removed)) else {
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
fn docked_ids(windows: &Windows, side: DockSide) -> Vec<api::WindowId> {
    windows
        .iter()
        .filter(|(_, window)| window.ui.dock == side)
        .map(|(&id, _)| id)
        .collect()
}

/// Dock `carried` as a stack of its own at `index` in `side`.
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
        window.ui.maximized = false;

        if alone {
            window.ui.region = None;
        }

        window.ui.share = None;
    }
}

/// Select an insertion position from the midpoints of what is already in a
/// dock, which makes each half of a thing target the gap on that side.
fn dock_insertion_index(pointer: f64, midpoints: &[f64]) -> usize {
    midpoints
        .iter()
        .position(|midpoint| pointer < *midpoint)
        .unwrap_or(midpoints.len())
}

fn resized(start: WinUi, edges: ResizeEdges, dx: f64, dy: f64, viewport: (f64, f64)) -> WinUi {
    let mut ui = start.clone();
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
    Changed,
    ViewportResized,
    SetOpenWindows(OpenWindows),
    SetMixView(MixView),
    SetSurfaceView(SurfaceView),
    SetSurfaceEditing(SurfaceId, bool),
    SetEditing(MixViewId, bool),
    SetSettingsTab(SettingsTab),
    SelectPlugin(ChainHost, Option<PluginId>),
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
    HideWindowMenu,
    CloseOthers(api::WindowId),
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
    pub(crate) meters: MeterConfig,
    pub(crate) analyzer: AnalyzerConfig,
    pub(crate) graph: api::GraphConfig,
    pub(crate) solo: api::SoloConfig,
    pub(crate) server: api::ServerConfig,
    pub(crate) tracks: api::TracksConfig,
    pub(crate) theme: ThemeConfig,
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
    _global_handle: ContextHandle<Global>,
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    _dcas: Listener<Change<api::DcaId>>,
    _sessions: Listener<()>,
    _plugins: Listener<Change<api::ChainHost>>,
    _config: Listener<Change<api::ConfigKey>>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    errors: ErrorSink,
    _errors_handle: ContextHandle<ErrorSink>,
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    view: MixView,
    _view_handle: ContextHandle<MixView>,
    surfaces: SurfaceView,
    _surfaces_handle: ContextHandle<SurfaceView>,
    confirm_remove: bool,
    remove_anchor: NodeRef,
    viewport_listener: Option<ViewportListener>,
    windows: Windows,
    window_refs: RefCell<HashMap<api::WindowId, NodeRef>>,
    tab_refs: RefCell<HashMap<api::WindowId, NodeRef>>,
    title_refs: RefCell<HashMap<api::WindowId, NodeRef>>,
    plugin_selects: RefCell<HashMap<ChainHost, Callback<Option<PluginId>>>>,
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
    dock_widths: [f64; 2],
    layout_payload: Option<api::Value>,
    stored: RefCell<HashMap<api::WindowId, api::Value>>,
    dirty: RefCell<BTreeSet<api::WindowId>>,
    drag: Option<Drag>,
    drag_layout: Option<DragLayout>,
    window_menu: Option<(api::WindowId, (f64, f64))>,
    dock_target: Option<DockTarget>,
    rta_open: bool,
    rta_was_active: bool,
    resize: Option<Resize>,
    dock_resize: Option<DockResize>,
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

    /// One host's plugin editor's selection callback, made once. Memoised so a
    /// render hands down the same thing it did last time; see `plugin_selects`.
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

    /// The window showing in a stack, which is whichever of them was last
    /// brought forward.
    fn front_of(&self, stack: &[api::WindowId]) -> Option<api::WindowId> {
        stack
            .iter()
            .max_by_key(|id| (self.ui(**id).z, **id))
            .copied()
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
                Some(index) => (rect.width() * self.dock_widths[index] / 100.0).max(DOCK_EDGE),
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

    /// The window's own menu, put up by a right-click on its titlebar or on a
    /// tab naming it.
    fn window_menu(&self, ctx: &Context<Self>) -> Option<Html> {
        let Some((id, at)) = self.window_menu else {
            return None;
        };

        let Some(kind) = self.kind(id) else {
            return None;
        };

        let link = ctx.link();
        let ui = self.ui(id);

        let row =
            |test: &'static str, icon: &'static str, label: AttrValue, msg: fn(Aim) -> Msg| {
                let aim = Aim { id, kind };

                let onclick =
                    link.batch_callback(move |_: MouseEvent| vec![msg(aim), Msg::HideWindowMenu]);

                html! {
                    <button type="button" class="menu-item" data-test={test} {onclick}>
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

        let restore = self.misplaced(kind, &ui).then(|| {
            row(
                "window-menu-restore",
                "arrow-uturn-left",
                self.l10n.text("window-restore-layout"),
                |aim| Msg::RestoreLayout(aim.id),
            )
        });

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

        Some(html! {
            <ContextMenu
                key="context-menu"
                icon={kind.icon()}
                prompt={self.window_title(kind)}
                at={at}
                on_close={link.callback(|()| Msg::HideWindowMenu)}
            >
                <menu-group>
                    {maximize}
                    {float}
                    {restore}
                </menu-group>
                <separator />
                <menu-group>
                    {others}
                    {close}
                </menu-group>
            </ContextMenu>
        })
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
        centered(ui, self.float_size_hint(id), viewport_size())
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

    /// Give a previously untouched docked window an entry of its own before
    /// another interaction (focus or minimize) makes it a persisted one.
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
    fn shipped(&self) -> DecodedLayout {
        DecodedLayout::shipped(self.global.server().borrow().satellite)
    }

    fn apply_layout(&mut self, layout: DecodedLayout) {
        self.windows = layout.windows;
        self.dock_widths = layout.dock_widths;
        self.publish_open();
    }

    /// Read the workspace back out of the session's settings.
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

        let Some(layout) = layout else {
            self.stored.borrow_mut().clear();
            self.layout_payload = None;
            return;
        };

        let mut next = HashMap::new();
        let mut stored = HashMap::new();
        let mut by_kind = HashMap::new();
        let mut duplicates = Vec::new();

        let mut windows = windows;
        windows.sort_by_key(|(id, _)| *id);

        for (id, payload) in windows {
            let Some(window) = decode_window(&payload) else {
                continue;
            };

            if let Some(&first) = by_kind.get(&window.kind) {
                duplicates.push((id, first));
                continue;
            }

            by_kind.insert(window.kind, id);
            next.insert(id, window);
            stored.insert(id, payload);
        }

        for (id, first) in duplicates {
            tracing::debug!(
                ?id,
                ?first,
                "dropping a second window showing the same thing"
            );
            self.stored.borrow_mut().remove(&id);
            self.global.remove_config(api::window_key(id), LAYOUT_SCOPE);
        }

        if !decode_layout(&layout) {
            return;
        }

        for (side, payload) in docks {
            let Some(side) = DockSide::from_field(side) else {
                continue;
            };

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

        for id in self.dirty.borrow().iter().copied() {
            let Some(window) = self.windows.get(&id) else {
                continue;
            };

            next.insert(id, window.clone());
        }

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
                WindowKind::Rules(RulesFilter::Port(port)) => ports.get(&port).is_none(),
                WindowKind::Rules(RulesFilter::Link(link)) => {
                    self.global.graph_links().borrow().get(&link).is_none()
                }
                WindowKind::Rules(RulesFilter::Device(node)) => {
                    self.global.graph_nodes().borrow().get(&node).is_none()
                }
                WindowKind::Routing(filter) => [filter.from, filter.to]
                    .into_iter()
                    .filter_map(RoutingEnd::to_bus)
                    .any(|bus| buses.get(&bus).is_none()),
                WindowKind::Surface(surface) => !self.surfaces.exists(surface),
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
    fn forget(&mut self, id: api::WindowId) {
        self.windows.remove(&id);
        self.stored.borrow_mut().remove(&id);
        self.global.remove_config(api::window_key(id), LAYOUT_SCOPE);
    }

    /// Tell the app which kinds of window are open, which is what everything
    /// outside this manager reads.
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
    fn persist_window(&mut self, id: api::WindowId) {
        let Some(window) = self.windows.get(&id) else {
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
    fn persist_dirty(&mut self) {
        let dirty = std::mem::take(&mut *self.dirty.borrow_mut());

        if dirty.is_empty() {
            return;
        }

        self.persist_layout();

        for id in dirty {
            self.persist_window(id);
        }
    }

    /// Where a window lands the first time it is opened.
    fn dock_for(&self, kind: WindowKind) -> DockSide {
        kind.default_dock()
    }

    /// Whether a window has been *put* somewhere other than where it opens,
    /// which is the one thing a restore has to undo and the only reason to offer
    /// one.
    fn misplaced(&self, kind: WindowKind, ui: &WinUi) -> bool {
        ui.floating || ui.dock != self.dock_for(kind)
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

    /// Record that a hand has decided where this window goes, so opening it
    /// again leaves it there.
    fn mark_arranged(&mut self, id: api::WindowId, arranged: bool) {
        if let Some(window) = self.windows.get_mut(&id)
            && window.ui.arranged != arranged
        {
            window.ui.arranged = arranged;
            self.dirty.borrow_mut().insert(id);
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
    fn persist_dock(&mut self, side: DockSide) {
        let (Some(field), Some(index)) = (side.field(), side.width_index()) else {
            return;
        };

        let Some(payload) = encode_dock(self.dock_widths[index]) else {
            self.errors
                .emit(Error::new(Message::SavingLayout, "the dock's share"));
            return;
        };

        self.persist_layout();

        self.global
            .set_config(api::dock_key(field), payload, LAYOUT_SCOPE);
    }

    /// Render one window (docked or floating) with its chrome and body.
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

        let on_drag_start = link.callback(move |e: MouseEvent| {
            if e.button() == MIDDLE_BUTTON {
                e.prevent_default();
                return Msg::Nothing;
            }

            if e.button() == SECONDARY_BUTTON {
                return Msg::Nothing;
            }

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
                    filter_effect={filter.effect}
                    kinds={ui.routing_kinds}
                    onkinds={link.callback(move |kinds| Msg::SetRoutingKinds(id, kinds))}
                    open={Rc::new(ui.routing_open.clone())}
                    onopen={self.window_routing_open(ctx, id)}
                    onwebsocketerror={ctx.props().onwebsocketerror.clone()}
                />
            },
            WindowKind::Tracks => html! {
                <Tracks ready={ctx.props().ready} />
            },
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
                let focus = ui.selected;
                let section = ui.section;
                let onselect = self.plugin_select(ctx, host);
                let onsection = self.plugin_section(ctx, WindowKind::Plugins(host));
                html! {
                    <Plugins mode={PluginsMode::Chain} {host} {focus} {section} {onselect} {onsection} />
                }
            }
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
            WindowKind::Midi(only) => html! { <MidiMappings {only} /> },
            WindowKind::MidiMapping(id) => html! { <MidiMappingConfig {id} /> },
            WindowKind::MidiMonitor(only) => html! { <MidiMonitor {only} /> },
            WindowKind::Controllers(only) => html! { <Controllers {only} /> },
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

        let dragging = self.drag.is_some_and(|drag| drag.id == id && drag.moved);

        let title = tabs.is_none().then(|| {
            html! {
                <>
                    {self.window_icon(kind)}
                    <span class="window-title-text">{self.window_title(kind)}</span>
                </>
            }
        });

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
            (
                classes!("window", dragging.then_some("window-dragging")),
                share.map(|share| format!("flex: 0 0 {share}%; min-height: 0;")),
            )
        };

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
            <div
                key={id.get()}
                data-window={self.window_key(kind)}
                {class}
                style={style}
                ref={self.window_ref(id)}
            >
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
                        onmouseup={on_release}
                    >
                        {title}

                        {tabs}

                        <span
                            class="window-actions"
                            onmousedown={Callback::from(|e: MouseEvent| e.stop_propagation())}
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

    /// What a window is called in its titlebar and on its tab.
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
        if let WindowKind::Surface(surface) = id {
            return self.surfaces.name_of(surface, &self.l10n);
        }

        if let WindowKind::Mix(view) = id {
            if let Some(feeding) = self.view.feeding(view) {
                let named = match feeding {
                    Feeding::Dca(dca_id) => {
                        let dcas = self.global.dcas().borrow();
                        dcas.get(&dca_id)
                            .map(|dca| (dca.name.clone(), "window-mix-connect"))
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
            ConfigTarget::Controller(id) => {
                let held = controllers::held(&self.global, id)?;
                Some(controllers::label(id, &held))
            }
            ConfigTarget::Node(id) => {
                let held = nodes::held(&self.global, id)?;
                Some(held.label(&held.node).to_owned())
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

    /// What the edit window's own buttons act on: the end whose wiring it can
    /// follow, what that end carries, and the noun to call it when asking
    /// whether to delete it.
    fn config_actions(&self, target: ConfigTarget) -> Option<(Wired, Signal, AttrValue)> {
        match target {
            ConfigTarget::Port(port_id) => {
                let ports = self.global.ports().borrow();
                let port = ports.get(&port_id)?;

                Some((
                    Wired::Port(port.direction, port_id),
                    port.signal,
                    self.l10n.text("config-noun-port"),
                ))
            }
            ConfigTarget::Bus(bus_id) => {
                let buses = self.global.buses().borrow();
                let bus = buses.get(&bus_id)?;

                Some((
                    Wired::Bus(bus_id),
                    bus.signal,
                    self.l10n.text("config-noun-bus"),
                ))
            }
            ConfigTarget::BusInput(..)
            | ConfigTarget::Dca(..)
            | ConfigTarget::Controller(..)
            | ConfigTarget::Node(..) => None,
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

        if let WindowKind::Routing(_) = id {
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

        if let WindowKind::Plugin(host, plugin) = id {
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

        if id == WindowKind::Settings {
            return self.raw_button(ctx, api::RawTarget::Global);
        }

        if id == WindowKind::Session && self.session_aim() == Some(ctx.props().session) {
            return self.raw_button(ctx, api::RawTarget::Session);
        }

        if let Some(whole) = id.unfiltered() {
            return self.clear_filter(ctx, id, whole);
        }

        if id == WindowKind::Config
            && let Some(target) = self.config_aim()
            && let Some((wired, signal, noun)) = self.config_actions(target)
        {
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

            let wiring = |axis: RoutingAxis, test, hint, icon| {
                let routes = wired.matrix(axis, signal);

                html! {
                    <span
                        class="window-btn"
                        title={self.l10n.msg(hint, &args([("noun", noun.as_str())]))}
                        data-test={test}
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::Press(WindowKind::Routing(routes), Press::Show)
                        })}
                    >
                        <span class={classes!("icon", icon)} />
                    </span>
                }
            };

            return html! {
                <>
                    {wiring(
                        RoutingAxis::To,
                        "config-routes-in",
                        "config-routes-in-hint",
                        "arrow-right-end-on-rectangle",
                    )}
                    {wiring(
                        RoutingAxis::From,
                        "config-routes-out",
                        "config-routes-out-hint",
                        "arrow-right-start-on-rectangle",
                    )}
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
    fn render_tabs(
        &self,
        ctx: &Context<Self>,
        stack: &[api::WindowId],
        front: Option<api::WindowId>,
        dropping: Option<usize>,
    ) -> Option<Html> {
        if stack.len() < 2 && dropping.is_none() {
            return None;
        }

        let carried = self
            .drag
            .filter(|drag| drag.moved)
            .map(|drag| drag.id)
            .filter(|id| stack.contains(id));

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

            if carried == Some(id) && mark.is_some() {
                continue;
            }

            let Some(kind) = self.kind(id) else {
                continue;
            };

            let onclick = ctx.link().callback(move |_: MouseEvent| Msg::Focus(id));

            let ondrag = ctx.link().callback(move |e: MouseEvent| {
                e.stop_propagation();

                if e.button() == MIDDLE_BUTTON {
                    e.prevent_default();
                    return Msg::Nothing;
                }

                if e.button() == SECONDARY_BUTTON {
                    return Msg::Nothing;
                }

                Msg::DragStart(id, DragFrom::Tab, e)
            });

            let onauxclick = ctx.link().batch_callback(move |e: MouseEvent| {
                e.stop_propagation();

                (e.button() == MIDDLE_BUTTON && kind.closable()).then(|| {
                    e.prevent_default();
                    Msg::Close(kind)
                })
            });

            let onrelease = ctx.link().callback(|_: MouseEvent| Msg::DragEnd(true));

            let onkeydown = ctx.link().batch_callback(move |e: KeyboardEvent| {
                matches!(e.key().as_str(), "Enter" | " ").then(|| {
                    e.prevent_default();
                    Msg::Focus(id)
                })
            });

            let close = kind.closable().then(|| {
                html! {
                    <button
                        type="button"
                        class="tab-close"
                        title={self.l10n.text("window-close")}
                        data-test="tab-close"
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
                <div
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
                    data-tab={self.window_key(kind)}
                    title={self.window_title(kind)}
                    onmousedown={ondrag}
                    onmouseup={onrelease}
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
            Msg::ViewportResized => {
                let mut changed = self.contain_floating();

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
                let active = self.rta_active();

                if active && !self.rta_was_active {
                    self.rta_open = true;
                    self.open_analyzer();
                }

                self.rta_was_active = active;

                self.load_layout();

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

                if should_persist {
                    for kind in opened {
                        let id = self.find_or_create(kind);

                        if let Some(window) = self.windows.get_mut(&id) {
                            window.open = true;
                        }

                        self.dirty.borrow_mut().insert(id);

                        if !self.ui(id).arranged {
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
            Msg::SelectPlugin(host, plugin) => {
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

                let side = self.dock_for(kind);
                self.place_in_dock(id, side);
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
            Msg::HideWindowMenu => self.window_menu.take().is_some(),
            Msg::WebSocketError(error) => {
                self.errors.emit(Error::from(error));
                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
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

            if window.ui.maximized {
                maximized.push(node);
            } else {
                floating.push(node);
            }
        }

        let catcher = if self.drag.is_some() {
            Some(html! {
                <div
                    key="drag-catcher"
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
                    key="drag-catcher"
                    class={classes!("window-drag-catcher", format!("window-resizing-{edge}"))}
                    onmousemove={ctx.link().callback(Msg::ResizeMove)}
                    onmouseup={ctx.link().callback(|_| Msg::ResizeEnd)}
                    onmouseleave={ctx.link().callback(|_| Msg::ResizeEnd)}
                />
            })
        } else if self.dock_resize.is_some() {
            Some(html! {
                <div
                    key="drag-catcher"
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
                        key="drag-catcher"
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

            let style = self
                .dock_width(side)
                .map(|percent| format!("flex: 0 0 {percent}%; width: {percent}%;"));

            (occupied || targeted || reserved).then(|| {
                html! {
                    <div key={format!("dock-{side}")} class={classes!("window-dock", side.class())} style={style}>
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
                            "window-dock-seam",
                            side.seam_class(),
                            self.dock_resize
                                .is_some_and(|resize| resize.side == side)
                                .then_some("window-dock-seam-active"),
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
                <div key="center" class="workspace-center">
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
        OldRoutingSide, Opened, Release, ResizeEdges, RoutingAxis, RoutingEnd, RoutingFilter,
        RoutingKind, RoutingKinds, RoutingSide, RoutingSignal, RulesFilter, Section, SettingsTab,
        SurfaceId, WINDOW_VERSION, WinUi, Window, WindowKind, bring_to_front, centered, contained,
        decode_dock, decode_layout, decode_window, dock_insertion_index, dock_window_at,
        encode_dock, encode_layout, encode_window, order_in_stack, resized, resized_dock,
        resized_stack, sort_for_render, stack_shares,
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
        decode_window(&encode_window(window).unwrap()).unwrap()
    }

    /// **A patchbay row comes back as the matrix that swallowed it**, on the
    /// axis that side used to be. The windows are gone; the rows are not, and a
    /// kind nothing answers for is a row dropped — which costs somebody their
    /// whole workspace rather than one window of it.
    #[test]
    fn a_patchbay_row_comes_back_as_the_matrix() {
        let port = PortId::new(4);

        let envelope = encode_window(&Window {
            kind: WindowKind::Tracks,
            ui: window(),
            open: true,
        })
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
            WindowKind::Inspector,
            WindowKind::Rules(RulesFilter::All),
            WindowKind::Rules(RulesFilter::Port(PortId::new(3))),
            WindowKind::Rules(RulesFilter::Link(GraphLinkId::new(5))),
            WindowKind::Routing(RoutingFilter {
                from: RoutingEnd::Port(PortId::new(1)),
                to: RoutingEnd::Bus(BusId::new(3)),
                effect: None,
                seed: None,
            }),
            WindowKind::Routing(RoutingFilter {
                from: RoutingEnd::Device(GlobalId::new(4)),
                to: RoutingEnd::Port(PortId::new(2)),
                effect: None,
                seed: None,
            }),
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

    /// **A desk whose arrangement predates the merge comes back showing the
    /// machine.** The patchbay was a window of its own when these rows were
    /// written, so no stored side has an answer for `devices`, `audio` or
    /// `midi` — and the answer they have to come back with is the one that puts
    /// what used to be a whole window on screen.
    #[test]
    fn a_routing_side_stored_before_the_merge_still_shows_the_machine() {
        let old = api::value_of(&OldRoutingSide {
            ports: true,
            buses: true,
            control: false,
        })
        .expect("a side of three flags is storable");

        let side = old
            .decode::<RoutingSide>()
            .expect("a side written before the merge still decodes");

        assert!(
            side.devices,
            "a stored arrangement came back with no devices"
        );
        assert!(side.audio, "a stored arrangement came back with no audio");
        assert!(side.midi, "a stored arrangement came back with no MIDI");

        assert!(side.ports);
        assert!(side.buses);
        assert!(
            !side.control,
            "a kind switched off before the merge came back on"
        );
    }

    /// **The far-side switch is new, and the answer beside it is not.** A side
    /// written while a port had one switch said what that axis showed on its own
    /// side, so that is the field it has to come back in: read as the new switch
    /// instead, a desk that had turned its ports off would open with them on and
    /// the answer it did give lost.
    #[test]
    fn a_side_stored_before_the_far_switch_keeps_the_answer_it_gave() {
        let old = api::value_of(&OldRoutingSide {
            ports: false,
            buses: true,
            control: true,
        })
        .expect("a side of three flags is storable");

        let side = old
            .decode::<RoutingSide>()
            .expect("a side written before the far switch still decodes");

        assert!(!side.ports, "an axis came back showing what it was hiding");
        assert!(side.facing, "the switch nobody has answered for is off");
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

        let payload = encode_window(&Window {
            kind: WindowKind::Routing(RoutingFilter::default()),
            ui: WinUi {
                routing_open: open.clone(),
                ..window()
            },
            open: true,
        })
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
        let payload = encode_window(&Window {
            kind: WindowKind::Settings,
            ui: window(),
            open: true,
        })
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
    #[test]
    fn a_stored_share_survives_a_resize_and_a_press_that_never_moved() {
        assert_eq!(resized_dock(DockSide::Right, 30.0, 0.0, 1920.0), 30.0);
        assert_eq!(resized_dock(DockSide::Right, 30.0, 0.0, 1280.0), 30.0);
        assert_eq!(resized_dock(DockSide::Right, 30.0, 0.0, 800.0), 30.0);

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

    /// A window dragged out of the centre asks for the whole screen, and floating
    /// it at that size would cover everything it was pulled off.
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
