//! The routing-window vocabulary: which axis, which kind of thing, which
//! signal, and what a filter or a rules window is narrowed to.

use std::fmt;

use api::{BusId, ChainHost, Direction, GlobalId, GraphLinkId, PluginId, PortId, Signal};
use musli::{Decode, Encode};

use crate::l10n::{Phrases, args};
use crate::state::Global;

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
    pub(super) fn parse(token: &str) -> Self {
        if let Some(id) = token.strip_prefix("bus:") {
            return id.parse().ok().map(Self::Bus).unwrap_or_default();
        }

        if let Some(id) = token.strip_prefix("node:") {
            return id.parse().ok().map(Self::Device).unwrap_or_default();
        }

        if let Some(id) = token.strip_prefix("port:") {
            return id.parse().ok().map(Self::port).unwrap_or_default();
        }

        Self::All
    }
}

impl fmt::Display for RoutingEnd {
    /// The token a stored filter keeps and a window is keyed by. Every end says
    /// what it is; see [`StoredFilter`].
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::All => Ok(()),
            Self::Port(id) => write!(f, "port:{id}"),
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
    pub(crate) chain: Option<ChainHost>,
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

    /// **Whose the ends of this kind are**, where the kind settles it. Every
    /// part of the desk is livemix's own, so only the device run holds both and
    /// has to be asked a node at a time; see [`RoutingOrigin::of`].
    pub(crate) fn origin(self) -> Option<RoutingOrigin> {
        match self {
            RoutingKind::Devices => None,
            _ => Some(RoutingOrigin::Internal),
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

/// **Who made the thing one end stands for**, which is neither what kind of
/// thing it is nor what it carries, and so a run of its own. Internal is
/// livemix's own doing — this desk and the devices it invents — where a
/// keyboard, a peer's port and another program's softsynth are External alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum RoutingOrigin {
    Internal,
    External,
}

impl RoutingOrigin {
    /// Both, in the order the run draws them.
    pub(crate) const ALL: [Self; 2] = [Self::Internal, Self::External];

    /// **Whose a device is, read off the identifier livemix gave it** rather
    /// than guessed at from a port's properties: a synthetic id is one this
    /// program minted for a device of its own, and nothing else wears one.
    pub(crate) fn of(id: GlobalId) -> Self {
        match api::is_synthetic(id) {
            true => Self::Internal,
            false => Self::External,
        }
    }

    /// The word on the `title`.
    pub(crate) fn key(self) -> &'static str {
        match self {
            RoutingOrigin::Internal => "routing-show-internal",
            RoutingOrigin::External => "routing-show-external",
        }
    }

    /// The word beside the glyph, cut to what fits a column of names.
    pub(crate) fn short_key(self) -> &'static str {
        match self {
            RoutingOrigin::Internal => "routing-show-internal-short",
            RoutingOrigin::External => "routing-show-external-short",
        }
    }

    /// The glyph it is drawn as: what livemix keeps indoors against what it
    /// finds outside.
    pub(crate) fn icon(self) -> &'static str {
        match self {
            RoutingOrigin::Internal => "home",
            RoutingOrigin::External => "globe-alt",
        }
    }

    /// What a browser test finds this toggle by. Scoped by axis, since each side
    /// is narrowed on its own.
    pub(crate) fn test(self, axis: RoutingAxis) -> &'static str {
        match (axis, self) {
            (RoutingAxis::From, RoutingOrigin::Internal) => "routing-from-internal",
            (RoutingAxis::From, RoutingOrigin::External) => "routing-from-external",
            (RoutingAxis::To, RoutingOrigin::Internal) => "routing-to-internal",
            (RoutingAxis::To, RoutingOrigin::External) => "routing-to-external",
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
    pub(crate) devices: bool,
    #[musli(default = shown)]
    pub(crate) audio: bool,
    #[musli(default = shown)]
    pub(crate) midi: bool,
    #[musli(default = shown)]
    pub(crate) internal: bool,
    #[musli(default = shown)]
    pub(crate) external: bool,
}

/// See [`RoutingSide`]: what a kind nobody has stored an answer for is.
fn shown() -> bool {
    true
}

impl RoutingSide {
    /// **A port switch is stored as the side of the axis it is**, not as the
    /// direction it names: the direction a switch means turns over between the
    /// axes, where "the lines this axis routes from" is the same thing on both.
    fn of(&mut self, kind: RoutingKind, axis: RoutingAxis) -> &mut bool {
        match kind {
            RoutingKind::Ports(direction) if direction == axis.desk() => &mut self.ports,
            RoutingKind::Ports(_) => &mut self.facing,
            RoutingKind::Buses => &mut self.buses,
            RoutingKind::Control(_) => &mut self.control,
            RoutingKind::Devices => &mut self.devices,
        }
    }

    fn signal(&mut self, signal: RoutingSignal) -> &mut bool {
        match signal {
            RoutingSignal::Audio => &mut self.audio,
            RoutingSignal::Midi => &mut self.midi,
        }
    }

    fn origin(&mut self, origin: RoutingOrigin) -> &mut bool {
        match origin {
            RoutingOrigin::Internal => &mut self.internal,
            RoutingOrigin::External => &mut self.external,
        }
    }

    /// A side drawing nothing at all, which is what a seed is built up from.
    ///
    /// **Both origins stay on.** A seed names the kinds it wants drawn, and who
    /// made a thing is not part of that sentence — a seed left with neither
    /// origin would draw nothing whatever kinds it asked for, which is not what
    /// any press asking where an end is wired means.
    fn none() -> Self {
        Self {
            ports: false,
            facing: false,
            buses: false,
            control: false,
            devices: false,
            audio: false,
            midi: false,
            internal: true,
            external: true,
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
            devices: true,
            audio: true,
            midi: true,
            internal: true,
            external: true,
        }
    }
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

    /// The same set with one origin on one side turned the other way.
    pub(crate) fn toggled_origin(mut self, axis: RoutingAxis, origin: RoutingOrigin) -> Self {
        let side = match axis {
            RoutingAxis::From => &mut self.from,
            RoutingAxis::To => &mut self.to,
        };

        let shown = side.origin(origin);
        *shown = !*shown;
        self
    }

    /// **Whether what this origin made is drawn on this side**, which is asked
    /// of the whole side and not of the device run alone: the desk's own ends
    /// are livemix's doing too, so turning Internal off takes them with it.
    pub(crate) fn made(self, axis: RoutingAxis, origin: RoutingOrigin) -> bool {
        let mut side = self.side(axis);
        *side.origin(origin)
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

    /// Both sides of one effect: what feeds each of its inputs and where each of
    /// its outputs goes. The window an effect's own chrome opens, and the one
    /// the key grids used to be.
    pub(crate) fn effect(host: ChainHost, plugin: PluginId) -> Self {
        Self {
            effect: Some((host, plugin)),
            ..Self::default()
        }
    }

    /// Every effect on one strip's chain, both sides of each: the strip-wide
    /// view of what [`RoutingFilter::effect`] shows for one of them.
    pub(crate) fn chain(host: ChainHost) -> Self {
        Self {
            chain: Some(host),
            ..Self::default()
        }
    }

    /// The chain whose effects alone are drawn, whether one effect or the whole
    /// chain is what the filter names.
    pub(crate) fn narrowed_host(self) -> Option<ChainHost> {
        self.effect.map(|(host, _)| host).or(self.chain)
    }

    /// **One of a plugin's own ports, on the axis it stands on**: the strip the
    /// plugin runs on pinned to that axis so only that strip and its effect are
    /// drawn there, and the other axis left whole because that is where the
    /// thing to wire it to has to be. An output is a source, so it stands on the
    /// rows; an input is a destination, so it stands across the top.
    pub(crate) fn effect_port(host: ChainHost, plugin: PluginId, side: Direction) -> Self {
        let axis = match side {
            Direction::Output => RoutingAxis::From,
            Direction::Input => RoutingAxis::To,
        };

        let end = match host {
            ChainHost::Port { id } => RoutingEnd::port(id),
            ChainHost::Bus { id } => RoutingEnd::Bus(id),
        };

        Self::effect(host, plugin).with_end(axis, end)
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
    /// The rules that make or could make one crossing of the matrix between a
    /// strip, or one channel of it, and a device or one of its ports.
    Crossing {
        port: PortId,
        channel: Option<u32>,
        end: api::crossing::Endpoints,
    },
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

/// **What one end out in the graph is called**: the device, and the one port
/// of it after the device where the end is a single port.
pub(crate) fn graph_end_name(global: &Global, end: api::crossing::Endpoints) -> Option<String> {
    let nodes = global.graph_nodes().borrow();
    let ports = global.graph_ports().borrow();

    let (node, port) = match end {
        api::crossing::Endpoints::Node { id } => (id, None),
        api::crossing::Endpoints::Port { id } => {
            let port = ports.get(&id)?;
            (port.node, Some(port.label()))
        }
    };

    let node = nodes.get(&node)?;
    let device =
        crate::components::nodes::label(global, node.name().unwrap_or_default(), &node.label());

    Some(match port {
        Some(port) => format!("{device}: {port}"),
        None => device,
    })
}

/// What one keyed row is called, for the raw window's title.
pub(super) fn raw_subject(
    target: api::RawTarget,
    global: &Global,
    l10n: &Phrases,
) -> Option<String> {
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
        api::RawTarget::Controller { id } => crate::components::controllers::held(global, id)
            .map(|held| held.label(id))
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
                .map(|p| l10n.text(p.kind.label()).to_string())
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
pub(super) fn raw_token(target: api::RawTarget) -> String {
    match target {
        api::RawTarget::Global => "global".to_owned(),
        api::RawTarget::Session => "session".to_owned(),
        api::RawTarget::Port { id } => format!("port:{id}"),
        api::RawTarget::Bus { id } => format!("bus:{id}"),
        api::RawTarget::Dca { id } => format!("dca:{id}"),
        api::RawTarget::Controller { id } => format!("controller:{id}"),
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
