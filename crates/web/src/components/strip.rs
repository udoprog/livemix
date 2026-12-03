//! One strip of the mixer, and the whole of what one is.

use core::fmt;

use api::{
    BusId, Carries, ChainHost, ChannelMap, ControlStrip, ControlTarget, DcaId, DcaTarget,
    Direction, Insertion, MeterTaps, PluginId, PluginKind, Polarity, PortId, Style, Transfer,
};
use sockel::{Align, ClusterProps, Gap, Justify, stack};
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::{
    Block, Channel, ConfigTarget, Confirm, ControlAddress, Fader, Feeding, InlineToggle, Landing,
    Meter, MidiReadout, MixView, MixViewId, PeakReadout, Place, Places, PluginPicker, Readout,
    Rotary, SampleSource, Scale, StripControl, StripKey, StripLayout, StripLayoutConfig,
    StripTemplates, StripWidget, TapSelect, TapSetSelect, TemplateView, ValueField, block_row,
    block_row_of, channel_name, menu_row, menu_row_middle,
};
use crate::ctx::link_ctx;
use crate::gain;
use crate::knob::Knob;
use crate::l10n::{Phrases, args};
use crate::state::{self, BusInput, Change, Listener};
use crate::ui::{
    Carry, ContextMenu, Help, MenuRow, OpenWindows, Over, RoutingAxis, RoutingEnd, RoutingFilter,
    RoutingKind, RoutingSignal, RulesFilter, WindowKind, press,
};
use crate::wheel::Notch;

const MAX: u32 = gain::FADER_MAX;

/// One notch of the wheel on a fader: a two-hundredth of its travel, which is
/// about a fifth of a decibel over the region a fader is ridden in. This is the
/// notch every other control here is scaled against.
const NOTCH: Notch = Notch::new(5);

/// Which fader a strip is, which is the whole of what a strip is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum StripTarget {
    Port(Direction, PortId),
    Send(BusId, PortId),
    Bus(BusId),
    Dca(DcaId),
    BusOut(BusId, PortId, Flow),
    Direct(PortId, PortId, Flow),
}

/// Which way along a route a strip is looking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Flow {
    Sends,
    Receives,
}

impl fmt::Display for Flow {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Flow::Sends => write!(f, "sends"),
            Flow::Receives => write!(f, "receives"),
        }
    }
}

impl StripTarget {
    /// The one name this strip has on the mixer: what a view stores to hide
    /// it, what a drag carries, and what the bin removes.
    #[inline]
    pub(crate) fn key(self) -> StripKey {
        match self {
            StripTarget::Port(direction, id) => StripKey::Port(direction, id),
            StripTarget::Send(_, port) => StripKey::Port(Direction::Input, port),
            StripTarget::Bus(id) => StripKey::Bus(id),
            StripTarget::Dca(id) => StripKey::Dca(id),
            StripTarget::BusOut(bus, port, flow) => match flow {
                Flow::Sends => StripKey::Port(Direction::Output, port),
                Flow::Receives => StripKey::Bus(bus),
            },
            StripTarget::Direct(from, to, flow) => match flow {
                Flow::Sends => StripKey::Port(Direction::Output, to),
                Flow::Receives => StripKey::Port(Direction::Input, from),
            },
        }
    }

    /// Whether this strip is a *route* between two others rather than a strip in
    /// its own right.
    #[inline]
    pub(crate) fn is_route(self) -> bool {
        matches!(self, StripTarget::BusOut(..) | StripTarget::Direct(..))
    }

    /// The fader this strip rides, as [`api::UpdateStateRequest`] names it, or
    /// `None` where it rides none.
    #[inline]
    pub(crate) fn control(self) -> Option<ControlTarget> {
        Some(self.strip().target())
    }

    /// The same answer as an *address*: which strip a control drawn on this one
    /// belongs to.
    #[inline]
    pub(crate) fn strip(self) -> ControlStrip {
        match self {
            StripTarget::Port(direction, id) => ControlStrip::Port {
                direction,
                port: id,
            },
            StripTarget::Send(bus, port) => ControlStrip::Send { bus, port },
            StripTarget::Bus(id) => ControlStrip::Bus { bus: id },
            StripTarget::Dca(id) => ControlStrip::Dca { dca: id },
            StripTarget::BusOut(..) | StripTarget::Direct(..) => match self.key() {
                StripKey::Port(direction, id) => ControlStrip::Port {
                    direction,
                    port: id,
                },
                StripKey::Bus(id) => ControlStrip::Bus { bus: id },
                StripKey::Dca(id) => ControlStrip::Dca { dca: id },
            },
        }
    }

    /// What the cog opens: what this strip *is*, as opposed to where its fader
    /// happens to be.
    #[inline]
    pub(crate) fn config(self) -> ConfigTarget {
        match self {
            StripTarget::Port(_, id) => ConfigTarget::Port(id),
            StripTarget::Send(bus, port) => ConfigTarget::BusInput(bus, port),
            StripTarget::Bus(id) => ConfigTarget::Bus(id),
            StripTarget::Dca(id) => ConfigTarget::Dca(id),
            StripTarget::BusOut(bus, port, flow) => match flow {
                Flow::Sends => ConfigTarget::Port(port),
                Flow::Receives => ConfigTarget::Bus(bus),
            },
            StripTarget::Direct(from, to, flow) => match flow {
                Flow::Sends => ConfigTarget::Port(to),
                Flow::Receives => ConfigTarget::Port(from),
            },
        }
    }

    /// Where the meter beside the fader reads its frames.
    #[inline]
    pub(crate) fn sample(self) -> SampleSource {
        match self {
            StripTarget::Port(_, id) => SampleSource::Port(id),
            StripTarget::Send(bus, port) => SampleSource::BusInput(bus, port),
            StripTarget::Bus(id) => SampleSource::Bus(id),
            StripTarget::Dca(_) => SampleSource::None,
            StripTarget::BusOut(bus, port, flow) => match flow {
                Flow::Sends => SampleSource::Port(port),
                Flow::Receives => SampleSource::Bus(bus),
            },
            StripTarget::Direct(from, to, flow) => match flow {
                Flow::Sends => SampleSource::Port(to),
                Flow::Receives => SampleSource::Port(from),
            },
        }
    }

    /// The chain this fader sits in the middle of, when it has one.
    #[inline]
    pub(crate) fn host(self) -> Option<ChainHost> {
        match self {
            StripTarget::Port(_, id) => Some(ChainHost::Port { id }),
            StripTarget::Bus(id) => Some(ChainHost::Bus { id }),
            StripTarget::Send(..)
            | StripTarget::Dca(_)
            | StripTarget::BusOut(..)
            | StripTarget::Direct(..) => None,
        }
    }

    /// What a recording track would tap, or `None` for a strip with nothing to
    /// record.
    pub(crate) fn track(self) -> Option<api::TrackTarget> {
        match self {
            StripTarget::Port(_, id) => Some(api::TrackTarget::Port { id }),
            StripTarget::Bus(id) => Some(api::TrackTarget::Bus { id }),
            StripTarget::Send(..)
            | StripTarget::Dca(_)
            | StripTarget::BusOut(..)
            | StripTarget::Direct(..) => None,
        }
    }

    /// **The channel the traffic window can be attached to**, or `None` for a
    /// strip there is nothing to listen to on.
    ///
    /// **A bus is offered the watch on what reaches it, not on its MIDI flag.**
    /// A bus with MIDI support off is one that was not laid out for messages,
    /// not one that refuses them: the mixer's `refresh_feeds` is never told the
    /// flag, so such a bus goes on merging whatever is routed into it and
    /// passing it to any destination with a message endpoint. Reading the flag
    /// here left those messages with nothing to listen to them with, so the row
    /// follows the live [`Carries::events`] the desk publishes instead. The
    /// cost is that the row arrives and leaves as sources are patched in and
    /// out; a watch already taken is let go of from the traffic window's own
    /// list, so a row that goes away strands nothing.
    ///
    /// A port answers out of its own flag. It diverges nowhere, because its
    /// mask is the negotiated format and no MIDI channel is negotiated with the
    /// flag off. See [`Carries`].
    pub(crate) fn watchable(self, global: &Global) -> Option<api::MidiWatchTarget> {
        if let StripTarget::Bus(id) = self {
            let buses = global.buses().borrow();

            return buses
                .get(&id)?
                .carries
                .events
                .then_some(api::MidiWatchTarget::Bus { id });
        }

        let id = match self {
            StripTarget::Port(Direction::Input, id) => id,
            StripTarget::Send(_, port) => port,
            StripTarget::Direct(from, _, Flow::Receives) => from,
            _ => return None,
        };

        let ports = global.ports().borrow();
        let port = ports.get(&id)?;

        (port.direction == Direction::Input && port.midi_enabled)
            .then_some(api::MidiWatchTarget::Port { id })
    }

    /// **The end of the desk this strip's routing presses pin**, or `None` for
    /// a strip with no wiring of its own to show. See [`Wired`].
    #[inline]
    pub(crate) fn wired(self) -> Option<Wired> {
        match self {
            StripTarget::Port(direction, id) => Some(Wired::Port(direction, id)),
            StripTarget::Send(_, port) => Some(Wired::Port(Direction::Input, port)),
            StripTarget::Bus(id) => Some(Wired::Bus(id)),
            StripTarget::Dca(_) => None,
            StripTarget::BusOut(bus, port, flow) => Some(match flow {
                Flow::Sends => Wired::Port(Direction::Output, port),
                Flow::Receives => Wired::Bus(bus),
            }),
            StripTarget::Direct(from, to, flow) => Some(match flow {
                Flow::Sends => Wired::Port(Direction::Output, to),
                Flow::Receives => Wired::Port(Direction::Input, from),
            }),
        }
    }

    /// The rules behind this strip's links, for the strips that have any.
    #[inline]
    pub(crate) fn rules(self) -> Option<WindowKind> {
        let port = match self {
            StripTarget::Port(_, id) => id,
            StripTarget::Send(_, port) => port,
            StripTarget::Bus(_)
            | StripTarget::Dca(_)
            | StripTarget::BusOut(..)
            | StripTarget::Direct(..) => return None,
        };

        Some(WindowKind::Rules(RulesFilter::port(port)))
    }

    /// What this strip has actually got stored, key by key.
    #[inline]
    pub(crate) fn raw(self) -> api::RawTarget {
        match self {
            StripTarget::Port(_, id) => api::RawTarget::Port { id },
            StripTarget::Send(bus, port) => api::RawTarget::Send { bus, port },
            StripTarget::Bus(id) => api::RawTarget::Bus { id },
            StripTarget::Dca(id) => api::RawTarget::Dca { id },
            StripTarget::BusOut(bus, port, _) => api::RawTarget::BusOutput { bus, port },
            StripTarget::Direct(from, to, _) => api::RawTarget::DirectOut { from, to },
        }
    }

    /// Whether a signal actually passes through this strip.
    #[inline]
    pub(crate) fn signal(self) -> bool {
        !matches!(self, StripTarget::Dca(_))
    }

    /// What kind of thing this strip is working, for the browser tests and for
    /// anything reading the page.
    #[inline]
    fn kind(self) -> &'static str {
        match self {
            StripTarget::Port(..) => "port",
            StripTarget::Send(..) => "bus-input",
            StripTarget::Bus(_) => "bus",
            StripTarget::Dca(_) => "dca",
            StripTarget::BusOut(..) => "bus-output",
            StripTarget::Direct(..) => "direct",
        }
    }

    /// The picture of what this strip is. A menu belonging to one thing wears
    /// that thing rather than an ellipsis, which says only that a menu exists.
    #[inline]
    pub(crate) fn icon(self) -> &'static str {
        match self {
            StripTarget::Port(Direction::Input, _) | StripTarget::Send(..) => {
                "arrow-right-end-on-rectangle"
            }
            StripTarget::Port(Direction::Output, _)
            | StripTarget::BusOut(..)
            | StripTarget::Direct(..) => "arrow-right-start-on-rectangle",
            StripTarget::Bus(_) => "rectangle-stack",
            StripTarget::Dca(_) => "adjustments-horizontal",
        }
    }

    /// The tap points this strip offers.
    #[inline]
    pub(crate) fn tap_points(self) -> &'static [Insertion] {
        static AROUND_CHAINS: [Insertion; 4] = Insertion::ALL;
        static FADER_ONLY: [Insertion; 2] = Insertion::CHAINS;

        match self {
            StripTarget::Port(..) | StripTarget::Bus(_) => &AROUND_CHAINS,
            StripTarget::Send(..)
            | StripTarget::Dca(_)
            | StripTarget::BusOut(..)
            | StripTarget::Direct(..) => &FADER_ONLY,
        }
    }

    /// Which of this strip's own [`StripTarget::tap_points`] an insertion is
    /// read as. Every insertion answers one of them, including the sentinel
    /// nothing offers and, on a strip with no chains to sit around, the two
    /// points that name one.
    #[inline]
    pub(crate) fn tap_point(self, insertion: Insertion) -> Insertion {
        match self {
            StripTarget::Port(..) | StripTarget::Bus(_) => insertion.to_tap(),
            StripTarget::Send(..)
            | StripTarget::Dca(_)
            | StripTarget::BusOut(..)
            | StripTarget::Direct(..) => insertion.to_chain(),
        }
    }
}

impl From<ControlStrip> for StripTarget {
    /// The mixer's name for a strip an address names.
    fn from(strip: ControlStrip) -> Self {
        match strip {
            ControlStrip::Port {
                direction,
                port: id,
            } => StripTarget::Port(direction, id),
            ControlStrip::Send { bus, port } => StripTarget::Send(bus, port),
            ControlStrip::Bus { bus: id } => StripTarget::Bus(id),
            ControlStrip::Dca { dca: id } => StripTarget::Dca(id),
        }
    }
}

/// **One end of the desk a strip's routing presses pin**, which is a port on a
/// side of it or a bus. Everything else a strip can be - a send, a route, a DCA
/// - is either one of these seen from another angle or has no wiring at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wired {
    Port(Direction, PortId),
    Bus(BusId),
}

impl Wired {
    /// **What the matrix shows when this end is asked where it is wired**, one
    /// axis at a time: the end pinned on `axis`, and opposite it only the kinds
    /// the model lets it meet.
    pub(crate) fn matrix(self, axis: RoutingAxis, capabilities: api::Carries) -> RoutingFilter {
        let ports = RoutingKind::Ports(Direction::Input);
        let outputs = RoutingKind::Ports(Direction::Output);
        let carried = match (capabilities.audio, capabilities.events) {
            (true, false) => Some(RoutingSignal::Audio),
            (false, true) => Some(RoutingSignal::Midi),
            _ => None,
        };

        let (end, pinned, facing, carrying) = match (self, axis) {
            (Wired::Port(Direction::Input, id), RoutingAxis::To) => (
                RoutingEnd::port(id),
                ports,
                &[RoutingKind::Devices][..],
                carried,
            ),
            (Wired::Port(Direction::Input, id), RoutingAxis::From) => (
                RoutingEnd::port(id),
                ports,
                &[RoutingKind::Buses, outputs][..],
                None,
            ),
            (Wired::Port(Direction::Output, id), RoutingAxis::To) => (
                RoutingEnd::port(id),
                outputs,
                &[ports, RoutingKind::Buses][..],
                None,
            ),
            (Wired::Port(Direction::Output, id), RoutingAxis::From) => (
                RoutingEnd::port(id),
                outputs,
                &[RoutingKind::Devices][..],
                carried,
            ),
            (Wired::Bus(id), RoutingAxis::To) => {
                (RoutingEnd::Bus(id), RoutingKind::Buses, &[ports][..], None)
            }
            (Wired::Bus(id), RoutingAxis::From) => (
                RoutingEnd::Bus(id),
                RoutingKind::Buses,
                &[outputs][..],
                None,
            ),
        };

        let mut filter = RoutingFilter::wiring(axis, end, pinned, facing, carrying);

        if facing.contains(&RoutingKind::Devices)
            && capabilities.audio
            && capabilities.events
            && let Some(seed) = filter.seed.as_mut()
        {
            *seed = seed
                .carrying(axis.opposite(), RoutingSignal::Audio)
                .carrying(axis.opposite(), RoutingSignal::Midi);
        }

        filter
    }
}

pub(crate) enum Msg {
    PortsChanged(Change<PortId>),
    BusesChanged(Change<BusId>),
    DcasChanged(Change<DcaId>),
    PluginsChanged(Change<ChainHost>),
    MidiLearnChanged,
    SetL10n(Phrases),
    SetMixView(MixView),
    SetOpenWindows(OpenWindows),
    SetCarry(Carry),
    SetTemplates(TemplateView),
    SetInput(u32),
    SetTrim(i32),
    SetOutputGain(i32),
    SetBalance(i32),
    SetPolarity(usize, bool),
    ToggleMute,
    ToggleSolo,
    ToggleAnalyze,
    ToggleConnected,
    ToggleRecord,
    ResizeGrab(i32, f64, u32),
    ResizeMove(i32, f64),
    ResizeRelease,
    SetMeter(Insertion),
    SetMeters(MeterTaps),
    OpenConfig,
    ToggleWatch,
    Go(Place),
    ShowRoutes(Flow),
    ToggleShown,
    ToggleLinked,
    TogglePlugins(Option<PluginId>),
    TogglePluginEnabled(PluginId),
    ChainDragStart(PluginId),
    ChainDragEnd,
    ChainHoverDrop(Over),
    ChainLeaveDrop(Insertion, u32),
    ChainDrop(Over),
    OpenAdd(Option<(Insertion, u32)>),
    Add(PluginKind),
    DragStart,
    DragEnd,
    DragOver,
    Drop,
    ArmRemove(bool),
    ConfirmRemove,
    OpenMenu(bool),
    ToggleMenu,
    OpenPluginMenu(Option<PluginId>),
    ArmRemovePlugin(PluginId),
    DismissRemovePlugin,
    ConfirmRemovePlugin,
    SetSource(Insertion),
}

/// One effect of a strip's chain, as the strip itself shows it.
#[derive(Debug, Clone, PartialEq)]
struct ChainSlot {
    id: PluginId,
    kind: PluginKind,
    /// What the slot wears: the plugin's own name where it has been given one,
    /// and the kind's short tag otherwise. Two compressors on one strip are the
    /// same three letters twice until somebody says which is which.
    tag: String,
    /// The same, where a whole name fits: what a title and a confirmation say.
    title: String,
    enabled: bool,
    post_fader: bool,
}

/// How a strip is taking part in drag-to-reorder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reorder {
    Idle,
    Source,
    Target,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) target: StripTarget,
    pub(crate) view: MixViewId,
    #[prop_or_default]
    pub(crate) disabled: bool,
}

/// Everything a strip draws that it reads out of the model.
///
/// `carries` is what the channel is **configured** to carry - its audio layout
/// and its MIDI flag, through [`api::Carries::configured`] - and not what
/// routing happens to be delivering. A strip with no route into it is exactly
/// the strip you set up before the route exists, so it stays configurable and
/// keeps its shape while what feeds it changes.
///
/// **A strip greys only where it carries nothing at all**: no audio layout and
/// MIDI off. That greying is still per control and what cannot mean anything is
/// drawn and greyed rather than taken away, because a strip that drops a row
/// drops it out of the middle, which stands its mute and its solo out of line
/// with its neighbours'.
///
/// A meter is the exception and is simply not drawn, because a band for
/// something the channel does not carry says something false rather than
/// nothing. `audio_meter` and `midi_meter` say which bands there are, and they
/// are the same fact and no longer a preference: a MIDI band where MIDI is
/// enabled, an audio band where there is an audio layout, and nothing to set.
/// So a MIDI-enabled channel with nothing arriving shows an idle band.
///
/// **A DCA is the exception twice over.** It has no signal configuration of
/// its own, so `dca_carries` sums what its targets carry - and it never greys
/// whatever that sum says, because what a DCA rides can change at any moment
/// and setting one up in advance is the point.
#[derive(PartialEq)]
struct Look {
    name: String,
    style: Style,
    feeds: Option<Feeds>,
    channels: usize,
    carries: Carries,
    audio_meter: bool,
    midi_meter: bool,
    fader: Option<state::Fader>,
    analyze: bool,
    /// A send's single meter tap.
    meter: Option<Insertion>,
    /// The taps a port or bus strip meters at, one meter each.
    meters: Option<MeterTaps>,
    source: Option<Insertion>,
    trim: Option<f32>,
    /// An output port's gain on the way to its device. It shares the trim's
    /// layout cell, because a strip is one end of the desk or the other and
    /// never both.
    output_gain: Option<f32>,
    balance: Option<f32>,
    polarity: Option<Polarity>,
    record: Option<bool>,
    /// How wide the strip stands, in units, and which parts it stands where.
    width: u32,
    layout: StripLayout,
    receives: Option<bool>,
    sends: Option<bool>,
    /// Whether the thing this strip stands for is joined up, and so which way
    /// the link press goes. A route's link is offered whether or not the mixer
    /// is unlocked, because patching a send or a feed is ordinary mixing; a
    /// DCA assignment is arranging the desk and stays behind the lock.
    linked: Option<bool>,
    /// Whether a port's rules make links. Nothing else is connected or not.
    connected: Option<bool>,
    shown: Option<bool>,
    removable: bool,
    reorder: Option<Reorder>,
    editing: bool,
    plugins_open: bool,
    chain: Vec<ChainSlot>,
    enabled_plugins: usize,
}

/// What a strip draws, out of what its own row says and what the template it
/// borrows holds. A strip that has said nothing draws the arrangement livemix
/// ships.
fn layout_of(config: Option<&StripLayoutConfig>, templates: &StripTemplates) -> StripLayout {
    match config {
        Some(config) => config.resolve(templates),
        None => StripLayout::shipped(),
    }
}

/// The two ends of a send, in signal order.
#[derive(Debug, Clone, PartialEq)]
struct Feeds {
    from: String,
    into: String,
}

/// **What a DCA's fader can mean, which is what its targets carry between
/// them.** A DCA holds no signal configuration of its own - the width,
/// arrangement and desktop flag it does hold say nothing about signal - so this
/// is a sum of the two answers a port and a bus each give about themselves
/// rather than one of its own. It decides which meter bands a DCA is drawn
/// with; it does not decide whether a DCA is usable, because a DCA never greys.
pub(crate) fn dca_carries(global: &Global, dca: &state::Dca) -> Carries {
    let ports = global.ports().borrow();
    let buses = global.buses().borrow();

    let mut carries = Carries {
        audio: false,
        events: false,
    };

    for target in dca.targets.iter() {
        let rides = match *target {
            DcaTarget::Port { id } => ports.get(&id).map(|p| p.capabilities()),
            DcaTarget::Bus { id } => buses.get(&id).map(|b| b.capabilities()),
        };

        let Some(rides) = rides else {
            continue;
        };

        carries.audio |= rides.audio;
        carries.events |= rides.events;
    }

    carries
}

impl Look {
    /// Read the whole of what this strip draws, or `None` when the thing it
    /// draws is not there.
    fn of(
        global: &Global,
        l10n: &Phrases,
        view: &MixView,
        templates: &StripTemplates,
        id: MixViewId,
        target: StripTarget,
        chain_editing: bool,
    ) -> Option<Self> {
        let editing = view.editing(id);
        let feeding = view.feeding(id);
        let key = target.key();

        let flow = match target {
            StripTarget::Send(..) => feeding
                .and_then(Feeding::routes)
                .map_or(Flow::Receives, |(_, flow)| flow),
            _ => Flow::Receives,
        };

        let ridden = |rides: DcaTarget| match feeding {
            Some(Feeding::Dca(dca_id)) if editing => Some(
                global
                    .dcas()
                    .borrow()
                    .get(&dca_id)
                    .is_some_and(|dca| dca.targets.contains(&rides)),
            ),
            _ => None,
        };

        let mut look = match target {
            StripTarget::Port(direction, port_id) => {
                let ports = global.ports().borrow();
                let port = ports.get(&port_id)?;

                let carries = port.capabilities();

                Look {
                    name: port.name.clone(),
                    style: port.style,
                    feeds: None,
                    channels: port.kind.channels(),
                    carries,
                    audio_meter: carries.audio,
                    midi_meter: carries.events,
                    fader: Some(port.fader),
                    analyze: port.analyze,
                    meter: None,
                    meters: Some(port.meter),
                    trim: matches!(direction, Direction::Input).then_some(port.trim),
                    output_gain: matches!(direction, Direction::Output).then_some(port.output_gain),
                    polarity: matches!(direction, Direction::Input).then_some(port.polarity),
                    source: None,
                    balance: port.kind.is_stereo().then_some(port.balance),
                    record: Some(port.record),
                    width: port.width,
                    layout: layout_of(port.layout.as_ref(), templates),
                    receives: Some(matches!(direction, Direction::Output)),
                    sends: Some(matches!(direction, Direction::Input)),
                    linked: ridden(DcaTarget::Port { id: port_id }),
                    connected: port.disconnectable.then_some(port.connected),
                    shown: None,
                    removable: false,
                    reorder: None,
                    editing,
                    plugins_open: false,
                    chain: Vec::new(),
                    enabled_plugins: 0,
                }
            }
            StripTarget::Send(bus_id, port_id) => {
                let buses = global.buses().borrow();
                let bus = buses.get(&bus_id)?;
                let ports = global.ports().borrow();
                let from = ports.get(&port_id)?;

                let unrouted = BusInput::default();
                let send = bus.inputs.get(&port_id);
                let routed = send.is_some_and(|send| send.enabled);
                let state = send.unwrap_or(&unrouted);

                let (name, style, width) = match flow {
                    Flow::Receives => (from.name.clone(), from.style, from.width),
                    Flow::Sends => (bus.name.clone(), bus.style, bus.width),
                };

                let source_carries = from.capabilities();

                Look {
                    name,
                    style,
                    feeds: Some(Feeds {
                        from: from.name.clone(),
                        into: bus.name.clone(),
                    }),
                    channels: from.kind.channels(),
                    carries: source_carries,
                    audio_meter: source_carries.audio,
                    midi_meter: source_carries.events,
                    fader: Some(state.fader),
                    analyze: state.analyze,
                    meter: Some(state.meter),
                    meters: None,
                    source: Some(state.insertion),
                    trim: None,
                    output_gain: None,
                    balance: bus.kind.is_stereo().then_some(state.balance),
                    polarity: None,
                    record: None,
                    width,
                    layout: StripLayout::default(),
                    // In Sends the row names the bus, which offers both
                    // directions; in Feeds it names the input port.
                    receives: Some(matches!(flow, Flow::Sends)),
                    sends: Some(true),
                    linked: Some(routed),
                    connected: None,
                    shown: None,
                    removable: false,
                    reorder: None,
                    editing,
                    plugins_open: false,
                    chain: Vec::new(),
                    enabled_plugins: 0,
                }
            }
            StripTarget::Bus(bus_id) => {
                let buses = global.buses().borrow();
                let bus = buses.get(&bus_id)?;

                let carries = bus.capabilities();

                Look {
                    name: bus.name.clone(),
                    style: bus.style,
                    feeds: None,
                    channels: bus.kind.channels(),
                    carries,
                    audio_meter: carries.audio,
                    midi_meter: carries.events,
                    fader: Some(bus.fader),
                    analyze: bus.analyze,
                    meter: None,
                    meters: Some(bus.meter),
                    source: None,
                    trim: None,
                    output_gain: None,
                    balance: bus.kind.is_stereo().then_some(bus.balance),
                    polarity: None,
                    record: Some(bus.record),
                    width: bus.width,
                    layout: layout_of(bus.layout.as_ref(), templates),
                    receives: Some(true),
                    sends: Some(true),
                    linked: ridden(DcaTarget::Bus { id: bus_id }),
                    connected: None,
                    shown: None,
                    removable: false,
                    reorder: None,
                    editing,
                    plugins_open: false,
                    chain: Vec::new(),
                    enabled_plugins: 0,
                }
            }
            StripTarget::Dca(dca_id) => {
                let dcas = global.dcas().borrow();
                let dca = dcas.get(&dca_id)?;

                let carries = dca_carries(global, dca);

                Look {
                    name: dca.name.clone(),
                    style: dca.style,
                    feeds: None,
                    channels: 1,
                    carries,
                    audio_meter: carries.audio,
                    midi_meter: false,
                    fader: Some(dca.fader),
                    analyze: false,
                    meter: None,
                    meters: None,
                    source: None,
                    trim: None,
                    output_gain: None,
                    balance: None,
                    polarity: None,
                    record: None,
                    width: dca.width,
                    layout: layout_of(dca.layout.as_ref(), templates),
                    receives: Some(true),
                    sends: Some(false),
                    linked: None,
                    connected: None,
                    shown: None,
                    removable: false,
                    reorder: None,
                    editing,
                    plugins_open: false,
                    chain: Vec::new(),
                    enabled_plugins: 0,
                }
            }
            StripTarget::BusOut(bus_id, port_id, flow) => {
                let buses = global.buses().borrow();
                let bus = buses.get(&bus_id)?;
                let ports = global.ports().borrow();
                let to = ports.get(&port_id)?;

                let (name, style, channels, fader, width) = match flow {
                    Flow::Sends => (
                        to.name.clone(),
                        to.style,
                        to.kind.channels(),
                        to.fader,
                        to.width,
                    ),
                    Flow::Receives => (
                        bus.name.clone(),
                        bus.style,
                        bus.kind.channels(),
                        bus.fader,
                        bus.width,
                    ),
                };

                Look {
                    name,
                    style,
                    feeds: None,
                    channels,
                    carries: bus.capabilities(),
                    audio_meter: bus.capabilities().audio,
                    midi_meter: bus.capabilities().events,
                    fader: Some(fader),
                    analyze: false,
                    meter: None,
                    meters: None,
                    source: None,
                    trim: None,
                    output_gain: None,
                    balance: None,
                    polarity: None,
                    record: None,
                    width,
                    layout: StripLayout::default(),
                    // A route strip stands for the strip it routes *for*, so
                    // its menu offers the same watching rows that strip's own
                    // menu would: watching sends names the output port, and
                    // watching receives names the bus itself.
                    receives: Some(true),
                    sends: Some(matches!(flow, Flow::Receives)),
                    linked: Some(
                        !bus.output_delivery(to)
                            .is_empty(bus.kind.channels().max(1), to.kind.channels().max(1)),
                    ),
                    connected: None,
                    shown: None,
                    removable: false,
                    reorder: None,
                    editing,
                    plugins_open: false,
                    chain: Vec::new(),
                    enabled_plugins: 0,
                }
            }
            StripTarget::Direct(from_id, to_id, flow) => {
                let ports = global.ports().borrow();
                let from = ports.get(&from_id)?;
                let to = ports.get(&to_id)?;

                let far = match flow {
                    Flow::Sends => to,
                    Flow::Receives => from,
                };

                let far_carries = far.capabilities();

                Look {
                    name: far.name.clone(),
                    style: far.style,
                    feeds: None,
                    channels: far.kind.channels(),
                    carries: far_carries,
                    audio_meter: far_carries.audio,
                    midi_meter: far_carries.events,
                    fader: Some(far.fader),
                    analyze: false,
                    meter: None,
                    meters: None,
                    source: Some(from.direct_insertion(to_id)),
                    trim: None,
                    output_gain: None,
                    balance: None,
                    polarity: None,
                    record: None,
                    width: far.width,
                    layout: StripLayout::default(),
                    // A route strip stands for the strip it routes *for*, so
                    // its menu offers the same watching rows that strip's own
                    // menu would: here the port on the far side of the route.
                    receives: Some(matches!(flow, Flow::Sends)),
                    sends: Some(matches!(flow, Flow::Receives)),
                    linked: Some(
                        !from
                            .direct_delivery(to)
                            .is_empty(from.kind.channels().max(1), to.kind.channels().max(1)),
                    ),
                    connected: None,
                    shown: None,
                    removable: false,
                    reorder: None,
                    editing,
                    plugins_open: false,
                    chain: Vec::new(),
                    enabled_plugins: 0,
                }
            }
        };

        let route = target.is_route() || flow == Flow::Sends;

        look.shown = (!route).then(|| view.config(id).shows(key));
        look.removable = !route;

        look.reorder = (!route).then(|| {
            if view.dragging() == Some(key) {
                Reorder::Source
            } else if view.landing() == Some(Landing::Strip(key)) {
                Reorder::Target
            } else {
                Reorder::Idle
            }
        });

        if let Some(host) = target.host() {
            let plugins = global.plugins().borrow();

            look.plugins_open = chain_editing;
            look.enabled_plugins = plugins.enabled_count(host);
            look.chain = plugins
                .chain(host)
                .iter()
                .map(|plugin| ChainSlot {
                    id: plugin.id,
                    kind: plugin.kind,
                    tag: plugin.tag(l10n).to_string(),
                    title: plugin.title(l10n).to_string(),
                    enabled: plugin.enabled,
                    post_fader: plugin.insertion.is_post_fader(),
                })
                .collect();
        }

        Some(look)
    }
}

/// One unit of a strip's width, in CSS pixels. The stylesheet's `$strip-unit`,
/// said again here because a drag has to turn a distance into a count of them.
const STRIP_UNIT: f64 = 32.0;

/// A strip being pulled wider by its edge, and what it was when the pull
/// started - the width follows the whole distance travelled rather than each
/// step, so a drag that comes back where it began leaves the strip alone.
#[derive(Debug, Clone, Copy)]
struct Resize {
    pointer: i32,
    from: f64,
    units: u32,
}

pub(crate) struct Strip {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    view: MixView,
    _view_handle: Option<ContextHandle<MixView>>,
    windows: OpenWindows,
    _windows_handle: Option<ContextHandle<OpenWindows>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    carry: Carry,
    _carry_handle: Option<ContextHandle<Carry>>,
    templates: TemplateView,
    _templates_handle: Option<ContextHandle<TemplateView>>,
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    _dcas: Listener<Change<DcaId>>,
    _plugins: Listener<Change<ChainHost>>,
    _midi_learn: Listener<()>,
    look: Option<Look>,
    gain: Knob<u32>,
    chain_over: Option<Over>,
    chain_add: Option<(Insertion, u32)>,
    add_anchor: NodeRef,
    confirm_remove: bool,
    remove_anchor: NodeRef,
    strip_remove_anchor: NodeRef,
    menu_open: bool,
    menu_anchor: NodeRef,
    grip: NodeRef,
    resize: Option<Resize>,
    chain_editing: bool,
    plugin_menu: Option<PluginId>,
    plugin_menu_anchor: NodeRef,
    confirm_remove_plugin: Option<PluginId>,
    remove_plugin_anchor: NodeRef,
    presses: Presses,
}

/// The presses a strip carries that do not depend on anything it draws.
struct Presses {
    set_gain: Callback<i32>,
    unary: Callback<()>,
    type_gain: Callback<u32>,
    trim: Callback<i32>,
    output_gain: Callback<i32>,
    balance: Callback<i32>,
    link: Callback<MouseEvent>,
    shown: Callback<MouseEvent>,
    arm_remove: Callback<MouseEvent>,
    dismiss_remove: Callback<()>,
    confirm_remove: Callback<()>,
    config: Callback<MouseEvent>,
    watch: Callback<MouseEvent>,
    receives: Callback<MouseEvent>,
    sends: Callback<MouseEvent>,
    plugins: Callback<MouseEvent>,
    mute: Callback<MouseEvent>,
    solo: Callback<MouseEvent>,
    analyze: Callback<MouseEvent>,
    connected: Callback<MouseEvent>,
    record: Callback<MouseEvent>,
    menu: Callback<MouseEvent>,
    close_menu: Callback<()>,
    set_meter: Callback<Insertion>,
    set_meters: Callback<MeterTaps>,
    set_source: Callback<Insertion>,
    drag_start: Callback<DragEvent>,
    drag_end: Callback<DragEvent>,
    drag_over: Callback<DragEvent>,
    drop: Callback<DragEvent>,
    chain_drag_end: Callback<DragEvent>,
    add: Callback<PluginKind>,
    close_add: Callback<()>,
    close_plugin_menu: Callback<()>,
    dismiss_remove_plugin: Callback<()>,
    confirm_remove_plugin: Callback<()>,
}

impl Presses {
    fn new(link: &html::Scope<Strip>) -> Self {
        Self {
            set_gain: link.callback(|value: i32| Msg::SetInput(value.max(0) as u32)),
            unary: link.callback(|()| Msg::SetInput(gain::UNARY)),
            type_gain: link.callback(Msg::SetInput),
            trim: link.callback(Msg::SetTrim),
            output_gain: link.callback(Msg::SetOutputGain),
            balance: link.callback(Msg::SetBalance),
            link: link.callback(|_: MouseEvent| Msg::ToggleLinked),
            shown: link.callback(|_: MouseEvent| Msg::ToggleShown),
            arm_remove: link.callback(|_: MouseEvent| Msg::ArmRemove(true)),
            dismiss_remove: link.callback(|()| Msg::ArmRemove(false)),
            confirm_remove: link.callback(|()| Msg::ConfirmRemove),
            config: link.callback(|_: MouseEvent| Msg::OpenConfig),
            watch: link.callback(|_: MouseEvent| Msg::ToggleWatch),
            receives: link.callback(|_: MouseEvent| Msg::ShowRoutes(Flow::Receives)),
            sends: link.callback(|_: MouseEvent| Msg::ShowRoutes(Flow::Sends)),
            plugins: link.callback(|_: MouseEvent| Msg::TogglePlugins(None)),
            mute: link.callback(|_: MouseEvent| Msg::ToggleMute),
            solo: link.callback(|_: MouseEvent| Msg::ToggleSolo),
            analyze: link.callback(|_: MouseEvent| Msg::ToggleAnalyze),
            connected: link.callback(|_: MouseEvent| Msg::ToggleConnected),
            record: link.callback(|_: MouseEvent| Msg::ToggleRecord),
            menu: link.callback(|e: MouseEvent| {
                e.prevent_default();
                Msg::ToggleMenu
            }),
            close_menu: link.callback(|()| Msg::OpenMenu(false)),
            set_meter: link.callback(Msg::SetMeter),
            set_meters: link.callback(Msg::SetMeters),
            set_source: link.callback(Msg::SetSource),
            drag_start: link.callback(|e: DragEvent| {
                if let Some(transfer) = e.data_transfer() {
                    transfer.set_effect_allowed("move");
                    _ = transfer.set_data("text/plain", "strip");
                }

                Msg::DragStart
            }),
            drag_end: link.callback(|_: DragEvent| Msg::DragEnd),
            drag_over: link.callback(|e: DragEvent| {
                e.prevent_default();

                if let Some(data) = e.data_transfer() {
                    data.set_drop_effect("move");
                }

                Msg::DragOver
            }),
            drop: link.callback(|e: DragEvent| {
                e.prevent_default();
                Msg::Drop
            }),
            chain_drag_end: link.callback(|_: DragEvent| Msg::ChainDragEnd),
            add: link.callback(Msg::Add),
            close_add: link.callback(|()| Msg::OpenAdd(None)),
            close_plugin_menu: link.callback(|()| Msg::OpenPluginMenu(None)),
            dismiss_remove_plugin: link.callback(|()| Msg::DismissRemovePlugin),
            confirm_remove_plugin: link.callback(|()| Msg::ConfirmRemovePlugin),
        }
    }
}

impl Strip {
    /// Store how wide this strip stands, where that is not what it stands at
    /// already. A drag reports every pointer move, and a width that has not
    /// moved a whole unit is the same width.
    fn set_width(&self, ctx: &Context<Self>, units: u32) {
        let target = ctx.props().target.config();

        let at = match target {
            ConfigTarget::Port(id) => self.global.ports().borrow().get(&id).map(|p| p.width),
            ConfigTarget::Bus(id) => self.global.buses().borrow().get(&id).map(|b| b.width),
            ConfigTarget::Dca(id) => self.global.dcas().borrow().get(&id).map(|d| d.width),
            _ => None,
        };

        if at == Some(units) {
            return;
        }

        let key = api::ConfigField::Width.key();
        let value = api::Value::i64(i64::from(units));

        match target {
            ConfigTarget::Port(id) => self.global.set_port_config(id, key, value),
            ConfigTarget::Bus(id) => self.global.set_bus_config(id, key, value),
            ConfigTarget::Dca(id) => self.global.set_dca_config(id, key, value),
            _ => (),
        }
    }

    /// Whether the traffic window is listening to this channel.
    fn watched(&self, target: api::MidiWatchTarget) -> bool {
        self.global
            .configs()
            .borrow()
            .get(&api::MidiWatch::key(target))
            .and_then(api::MidiWatch::decode)
            .is_some()
    }

    /// Read what this strip draws again, reporting whether anything came out
    /// different.
    fn reread(&mut self, ctx: &Context<Self>) -> bool {
        let look = Look::of(
            &self.global,
            &self.l10n,
            &self.view,
            self.templates.templates(),
            ctx.props().view,
            ctx.props().target,
            self.chain_editing,
        );

        let moved = look
            .as_ref()
            .and_then(|look| look.fader)
            .is_some_and(|fader| {
                self.gain
                    .offer(gain::from_gain(fader.gain, gain::FADER_STEPS))
            });

        let changed = self.look != look;
        self.look = look;
        moved || changed
    }

    /// Whether a change naming one port is one this strip draws from.
    fn watches_port(&self, ctx: &Context<Self>, change: Change<PortId>) -> bool {
        let Change::One(id) = change else {
            return true;
        };

        match ctx.props().target {
            StripTarget::Port(_, port) | StripTarget::Send(_, port) => port == id,
            StripTarget::BusOut(_, port, _) => port == id,
            StripTarget::Direct(from, to, _) => from == id || to == id,
            StripTarget::Bus(_) | StripTarget::Dca(_) => false,
        }
    }

    /// Whether a change naming one bus is. A send's own fader lives on the bus
    /// it feeds, so a send is told this way rather than through its source port.
    fn watches_bus(&self, ctx: &Context<Self>, change: Change<BusId>) -> bool {
        let Change::One(id) = change else {
            return true;
        };

        match ctx.props().target {
            StripTarget::Bus(bus) | StripTarget::Send(bus, _) | StripTarget::BusOut(bus, _, _) => {
                bus == id
            }
            StripTarget::Port(..) | StripTarget::Dca(_) | StripTarget::Direct(..) => false,
        }
    }

    /// Whether a change naming one DCA is. Every strip watches the DCA whose
    /// assignments are on show, because the link button on it is that DCA's
    /// answer about this strip.
    fn watches_dca(&self, ctx: &Context<Self>, change: Change<DcaId>) -> bool {
        let Change::One(id) = change else {
            return true;
        };

        if self.view.feeding(ctx.props().view) == Some(Feeding::Dca(id)) {
            return true;
        }

        matches!(ctx.props().target, StripTarget::Dca(dca) if dca == id)
    }

    /// Whether a change naming one chain is this strip's rail.
    fn watches_plugins(&self, ctx: &Context<Self>, change: Change<ChainHost>) -> bool {
        let Change::One(host) = change else {
            return true;
        };

        ctx.props().target.host() == Some(host)
    }

    /// Send this strip's fader, which carries gain, mute and solo together.
    fn update_state(&self, ctx: &Context<Self>, fader: state::Fader) {
        let Some(control) = ctx.props().target.control() else {
            return;
        };

        self.global
            .update_state(control, fader.gain, fader.mute, fader.solo);
    }
}

impl Component for Strip {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link();

        let (global, _global_handle) = link_ctx::<Self, Global>(link, Callback::noop());

        let (view, _view_handle) = link_ctx(link, link.callback(Msg::SetMixView));

        let (windows, _windows_handle) = link_ctx(link, link.callback(Msg::SetOpenWindows));

        let (l10n, _l10n_handle) = link_ctx(link, link.callback(Msg::SetL10n));

        let (carry, _carry_handle) = link_ctx(link, link.callback(Msg::SetCarry));

        let (templates, _templates_handle) = link_ctx(link, link.callback(Msg::SetTemplates));

        let _ports = global.on_ports(link.callback(Msg::PortsChanged));
        let _buses = global.on_buses(link.callback(Msg::BusesChanged));
        let _dcas = global.on_dcas(link.callback(Msg::DcasChanged));
        let _plugins = global.on_plugins(link.callback(Msg::PluginsChanged));
        let _midi_learn = global.on_midi_learn(link.callback(|()| Msg::MidiLearnChanged));

        let chain_editing = false;

        let look = Look::of(
            &global,
            &l10n,
            &view,
            templates.templates(),
            ctx.props().view,
            ctx.props().target,
            chain_editing,
        );

        let initial = look
            .as_ref()
            .and_then(|look| look.fader)
            .map_or(0.0, |fader| fader.gain);

        Self {
            global,
            _global_handle,
            view,
            _view_handle,
            windows,
            _windows_handle,
            l10n,
            _l10n_handle,
            carry,
            _carry_handle,
            templates,
            _templates_handle,
            _ports,
            _buses,
            _dcas,
            _plugins,
            _midi_learn,
            look,
            gain: Knob::new(gain::from_gain(initial, gain::FADER_STEPS)),
            chain_over: None,
            chain_add: None,
            add_anchor: NodeRef::default(),
            confirm_remove: false,
            remove_anchor: NodeRef::default(),
            strip_remove_anchor: NodeRef::default(),
            menu_open: false,
            menu_anchor: NodeRef::default(),
            grip: NodeRef::default(),
            resize: None,
            chain_editing,
            plugin_menu: None,
            plugin_menu_anchor: NodeRef::default(),
            confirm_remove_plugin: None,
            remove_plugin_anchor: NodeRef::default(),
            presses: Presses::new(link),
        }
    }

    #[inline]
    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        let target = ctx.props().target;
        let view_id = ctx.props().view;

        match msg {
            Msg::PortsChanged(change) => self.watches_port(ctx, change) && self.reread(ctx),
            Msg::BusesChanged(change) => self.watches_bus(ctx, change) && self.reread(ctx),
            Msg::DcasChanged(change) => self.watches_dca(ctx, change) && self.reread(ctx),
            Msg::PluginsChanged(change) => self.watches_plugins(ctx, change) && self.reread(ctx),
            Msg::MidiLearnChanged => true,
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::SetMixView(view) => {
                self.view = view;
                self.reread(ctx)
            }
            Msg::SetOpenWindows(windows) => {
                self.windows = windows;
                self.reread(ctx)
            }
            Msg::SetTemplates(templates) => {
                self.templates = templates;
                self.reread(ctx)
            }
            Msg::SetCarry(carry) => {
                if !carry.is_carrying() {
                    self.chain_over = None;
                }

                self.carry = carry;
                true
            }
            Msg::SetInput(input) => {
                let input = input.min(MAX);

                if !self.gain.set(input) {
                    return false;
                }

                let Some(fader) = self.look.as_ref().and_then(|look| look.fader) else {
                    return false;
                };

                self.update_state(
                    ctx,
                    state::Fader {
                        gain: gain::to_gain(input, gain::FADER_STEPS),
                        ..fader
                    },
                );

                true
            }
            Msg::ToggleMute => {
                let Some(fader) = self.look.as_ref().and_then(|look| look.fader) else {
                    return false;
                };

                self.update_state(
                    ctx,
                    state::Fader {
                        mute: !fader.mute,
                        ..fader
                    },
                );

                false
            }
            Msg::ToggleSolo => {
                let Some(fader) = self.look.as_ref().and_then(|look| look.fader) else {
                    return false;
                };

                self.update_state(
                    ctx,
                    state::Fader {
                        solo: !fader.solo,
                        ..fader
                    },
                );

                false
            }
            Msg::SetOutputGain(knob) => {
                if let StripTarget::Port(_, port_id) = target {
                    self.global.set_port_output_gain(
                        port_id,
                        gain::trim_to_gain(knob.clamp(gain::TRIM_MIN, gain::TRIM_MAX)),
                    );
                }

                false
            }
            Msg::SetTrim(knob) => {
                if let StripTarget::Port(_, port_id) = target {
                    self.global.set_port_trim(
                        port_id,
                        gain::trim_to_gain(knob.clamp(gain::TRIM_MIN, gain::TRIM_MAX)),
                    );
                }

                false
            }
            Msg::SetBalance(knob) => {
                let balance = gain::balance_to_value(knob);

                match target {
                    StripTarget::Port(_, port_id) => self.global.set_port_balance(port_id, balance),
                    StripTarget::Send(bus_id, port) => {
                        self.global.set_bus_input_balance(bus_id, port, balance)
                    }
                    StripTarget::Bus(bus_id) => self.global.set_bus_balance(bus_id, balance),
                    StripTarget::Dca(_) | StripTarget::BusOut(..) | StripTarget::Direct(..) => {}
                }

                false
            }
            Msg::SetPolarity(channel, inverted) => {
                if let StripTarget::Port(_, port_id) = target {
                    self.global.set_port_polarity(port_id, channel, inverted);
                }

                false
            }
            Msg::ToggleAnalyze => {
                let Some(look) = &self.look else {
                    return false;
                };

                let analyze = !look.analyze;

                match target {
                    StripTarget::Port(_, port_id) => self.global.set_port_analyze(port_id, analyze),
                    StripTarget::Send(bus_id, port) => {
                        self.global.set_bus_input_analyze(bus_id, port, analyze)
                    }
                    StripTarget::Bus(bus_id) => self.global.set_bus_analyze(bus_id, analyze),
                    StripTarget::Dca(_) | StripTarget::BusOut(..) | StripTarget::Direct(..) => {}
                }

                false
            }
            Msg::ToggleConnected => {
                let (StripTarget::Port(_, port_id), Some(connected)) =
                    (target, self.look.as_ref().and_then(|look| look.connected))
                else {
                    return false;
                };

                self.global.set_port_config(
                    port_id,
                    api::ConfigField::Connected.key(),
                    api::Value::from(!connected),
                );
                false
            }
            Msg::ToggleRecord => {
                let Some(look) = &self.look else {
                    return false;
                };

                let Some(record) = look.record else {
                    return false;
                };

                let Some(target) = target.track() else {
                    return false;
                };

                self.global.set_strip_record(target, !record);
                false
            }
            Msg::SetMeter(meter) => {
                if let StripTarget::Send(bus_id, port) = target {
                    self.global.set_bus_input_meter(bus_id, port, meter);
                }

                false
            }
            Msg::SetMeters(meters) => {
                match target {
                    StripTarget::Port(_, port_id) => self.global.set_port_meter(port_id, meters),
                    StripTarget::Bus(bus_id) => self.global.set_bus_meter(bus_id, meters),
                    StripTarget::Send(..)
                    | StripTarget::Dca(_)
                    | StripTarget::BusOut(..)
                    | StripTarget::Direct(..) => {}
                }

                false
            }
            Msg::OpenConfig => {
                self.windows.edit(target.config());

                self.menu_open = false;
                true
            }
            Msg::ToggleWatch => {
                let Some(watching) = target.watchable(&self.global) else {
                    return false;
                };

                let key = api::MidiWatch::key(watching);

                if self.watched(watching) {
                    self.global.remove_config(key, api::MidiWatch::SCOPE);
                } else if let Some(payload) = api::MidiWatch.encode() {
                    self.global.set_config(key, payload, api::MidiWatch::SCOPE);

                    self.windows.show(WindowKind::MidiMonitor(None));
                }

                self.menu_open = false;
                true
            }
            Msg::Go(place) => {
                place.go(&self.windows);
                self.menu_open = false;
                true
            }
            Msg::ShowRoutes(flow) => {
                let offered = match flow {
                    Flow::Receives => self.look.as_ref().and_then(|look| look.receives),
                    Flow::Sends => self.look.as_ref().and_then(|look| look.sends),
                };

                if offered != Some(true) {
                    return false;
                }

                let feeding = match target {
                    StripTarget::Dca(dca_id) => Feeding::Dca(dca_id),
                    StripTarget::Send(bus, port) => {
                        // The displayed endpoint depends on the current view,
                        // while key() keeps the send's input identity.
                        let viewing = self
                            .view
                            .feeding(view_id)
                            .and_then(Feeding::routes)
                            .map_or(Flow::Receives, |(_, flow)| flow);
                        let key = match viewing {
                            Flow::Sends => StripKey::Bus(bus),
                            Flow::Receives => StripKey::Port(Direction::Input, port),
                        };
                        Feeding::Routes(key, flow)
                    }
                    StripTarget::Port(..)
                    | StripTarget::Bus(_)
                    | StripTarget::BusOut(..)
                    | StripTarget::Direct(..) => Feeding::Routes(target.key(), flow),
                };

                self.view
                    .set_config(view_id, self.view.config(view_id).with_feeding(feeding));
                self.menu_open = false;
                true
            }
            Msg::ToggleShown => {
                let Some(shown) = self.look.as_ref().and_then(|look| look.shown) else {
                    return false;
                };

                let key = target.key();

                self.view.set_shown(view_id, key, !shown);
                false
            }
            Msg::ToggleLinked if matches!(target, StripTarget::Send(..)) => {
                let StripTarget::Send(bus_id, port) = target else {
                    return false;
                };

                let Some(linked) = self.look.as_ref().and_then(|look| look.linked) else {
                    return false;
                };

                let channels = if !linked {
                    ChannelMap::AUTO
                } else {
                    ChannelMap::NONE
                };

                self.global.set_bus_input_channels(bus_id, port, channels);
                false
            }
            Msg::ToggleLinked if target.is_route() => {
                let Some(linked) = self.look.as_ref().and_then(|look| look.linked) else {
                    return false;
                };

                let channels = if !linked {
                    ChannelMap::AUTO
                } else {
                    ChannelMap::NONE
                };

                match target {
                    StripTarget::BusOut(bus_id, port, _) => {
                        self.global.set_bus_output_channels(bus_id, port, channels)
                    }
                    StripTarget::Direct(from, to, _) => {
                        self.global.set_port_output_channels(from, to, channels)
                    }
                    _ => return false,
                }

                false
            }
            Msg::ToggleLinked => {
                let rides = match target {
                    StripTarget::Port(_, id) => DcaTarget::Port { id },
                    StripTarget::Bus(id) => DcaTarget::Bus { id },
                    StripTarget::Send(..)
                    | StripTarget::Dca(_)
                    | StripTarget::BusOut(..)
                    | StripTarget::Direct(..) => return false,
                };

                let Some(Feeding::Dca(dca_id)) = self.view.feeding(view_id) else {
                    return false;
                };

                let Some(linked) = self.look.as_ref().and_then(|look| look.linked) else {
                    return false;
                };

                self.global.assign_dca(dca_id, rides, !linked);
                false
            }
            Msg::TogglePlugins(focus) => {
                let Some(host) = target.host() else {
                    return false;
                };

                match focus {
                    Some(plugin_id) => {
                        self.windows.open_at(host, plugin_id);
                        false
                    }
                    None => {
                        self.chain_editing = !self.chain_editing;
                        self.reread(ctx)
                    }
                }
            }
            Msg::TogglePluginEnabled(plugin_id) => {
                let Some(host) = target.host() else {
                    return false;
                };

                let Some(enabled) = self.look.as_ref().and_then(|look| {
                    look.chain
                        .iter()
                        .find(|slot| slot.id == plugin_id)
                        .map(|slot| slot.enabled)
                }) else {
                    return false;
                };

                self.global.set_plugin_enabled(host, plugin_id, !enabled);
                false
            }
            Msg::ChainDragStart(plugin_id) => {
                let Some(host) = target.host() else {
                    return false;
                };

                self.chain_over = None;
                self.carry.take_up(host, plugin_id);
                false
            }
            Msg::OpenAdd(gap) => {
                let gap = gap.map(|(insertion, position)| (insertion.to_chain(), position));

                if self.chain_add == gap {
                    return false;
                }

                self.chain_add = gap;
                true
            }
            Msg::Add(kind) => {
                let Some((insertion, position)) = self.chain_add.take() else {
                    return false;
                };

                if let Some(host) = target.host() {
                    self.global.add_plugin(host, kind, insertion, position);
                }

                true
            }
            Msg::ChainDragEnd => {
                self.chain_over = None;
                self.carry.put_down();
                false
            }
            Msg::ChainHoverDrop(over) => {
                if !self.carry.is_carrying() {
                    return false;
                }

                if self.chain_over == Some(over) {
                    return false;
                }

                self.chain_over = Some(over);
                true
            }
            Msg::ChainLeaveDrop(insertion, position) => {
                let left = self
                    .chain_over
                    .is_some_and(|over| over.is_at(insertion, position));

                if !left {
                    return false;
                }

                self.chain_over = None;
                true
            }
            Msg::ChainDrop(over) => {
                let (Some(carried), Some(host)) = (self.carry.get(), target.host()) else {
                    return false;
                };

                self.chain_over = None;
                self.carry.put_down();

                self.global.place_plugin(
                    carried.from,
                    carried.plugin_id,
                    host,
                    over.insertion,
                    over.position,
                    over.transfer,
                );

                true
            }
            Msg::DragStart => {
                self.view.take_up(target.key());
                false
            }
            Msg::DragEnd => {
                self.view.put_down();
                false
            }
            Msg::DragOver => {
                self.view.drag_over(Landing::Strip(target.key()));
                false
            }
            Msg::Drop => {
                let key = target.key();

                if let Some(source) = self.view.drop_on(Landing::Strip(key))
                    && let Some(delta) = source.distance_to(&self.global, key)
                {
                    source.reorder(&self.global, delta);
                }

                false
            }
            Msg::ResizeGrab(pointer, from, units) => {
                self.resize = Some(Resize {
                    pointer,
                    from,
                    units,
                });
                true
            }
            Msg::ResizeMove(pointer, at) => {
                let Some(resize) = self.resize else {
                    return false;
                };

                if resize.pointer != pointer {
                    return false;
                }

                let moved = (at - resize.from) / STRIP_UNIT;
                let units = (f64::from(resize.units) + moved).round().max(0.0);
                let units = api::clamp_strip_units(units as u32);

                self.set_width(ctx, units);
                false
            }
            Msg::ResizeRelease => self.resize.take().is_some(),
            Msg::ArmRemove(armed) => {
                self.confirm_remove = armed;
                true
            }
            Msg::ConfirmRemove => {
                self.confirm_remove = false;
                target.key().remove(&self.global);
                true
            }
            Msg::OpenMenu(open) => {
                self.menu_open = open;
                true
            }
            Msg::ToggleMenu => {
                self.menu_open = !self.menu_open;
                true
            }
            Msg::OpenPluginMenu(plugin_id) => {
                self.plugin_menu = plugin_id;
                true
            }
            Msg::ArmRemovePlugin(plugin_id) => {
                self.plugin_menu = None;
                self.confirm_remove_plugin = Some(plugin_id);
                true
            }
            Msg::DismissRemovePlugin => {
                self.confirm_remove_plugin = None;
                true
            }
            Msg::ConfirmRemovePlugin => {
                let Some(plugin_id) = self.confirm_remove_plugin.take() else {
                    return false;
                };

                let Some(host) = target.host() else {
                    return false;
                };

                self.global.remove_plugin(host, plugin_id);
                true
            }
            Msg::SetSource(insertion) => {
                match target {
                    StripTarget::Send(bus_id, port) => {
                        self.global.set_bus_input_insertion(bus_id, port, insertion);
                    }
                    StripTarget::Direct(from, to, _) => {
                        self.global.set_port_output_insertion(from, to, insertion);
                    }
                    _ => return false,
                }

                false
            }
        }
    }

    #[inline]
    /// A strip pointed at something else is a different strip, so everything it
    /// draws is read again. Yew has already compared the properties, so getting
    /// here means one of the three actually moved.
    fn changed(&mut self, ctx: &Context<Self>, _: &Self::Properties) -> bool {
        self.reread(ctx);
        true
    }

    #[inline]
    fn view(&self, ctx: &Context<Self>) -> Html {
        let Some(look) = &self.look else {
            return Html::default();
        };

        let link = ctx.link();
        let target = ctx.props().target;
        let signal = target.signal();

        // A strip greys only where the channel is set up to carry nothing at
        // all: no audio layout, and MIDI off. Anything it is set up to carry
        // leaves every control usable, because configuring a channel is what
        // you do before a route into it exists. The greying is still per
        // control - what cannot mean anything is drawn and greyed rather than
        // taken away - and a DCA never greys, because what it rides can change
        // at any moment and setting one up in advance is the point.
        let usable = !look.carries.is_empty() || matches!(target, StripTarget::Dca(_));

        // A chain needs something to run on: audio channels, or - on a bus,
        // which merges the events of everything sent to it - the notes it
        // carries. That is `chain_carries_midi` in the routing matrix.
        let hosts_chain = look.channels != 0
            || matches!(target.host(), Some(ChainHost::Bus { .. })) && look.carries.events;

        let notes_only = look.carries.events && !look.carries.audio;

        let nothing_reaches = self.l10n.text("strip-carries-nothing");

        let tap_prompt = if usable {
            self.l10n.text("strip-meter-tap-title")
        } else {
            nothing_reaches.clone()
        };

        let source_prompt = if usable {
            self.l10n.text("strip-source-tap-title")
        } else {
            nothing_reaches.clone()
        };

        let presses = &self.presses;

        let link_row = look.linked.map(|linked| {
            Block::new(
                class::LINK,
                "strip-link",
                self.l10n.text(if linked {
                    "strip-unlink-hint"
                } else {
                    "strip-link-hint"
                }),
            )
            .icon(if linked { "rectangle-group" } else { "plus" })
            .pressed(linked)
            .onclick(presses.link.clone())
        });

        let connected_hint = |connected: bool| {
            self.l10n.text(if connected {
                "strip-connected-hint"
            } else {
                "strip-disconnected-hint"
            })
        };

        let connected_icon = |connected: bool| if connected { "link" } else { "link-slash" };

        let connected_block = look.connected.map(|connected| {
            Block::new(
                class::STRIP_CONNECTED,
                "strip-connected",
                connected_hint(connected),
            )
            .icon(connected_icon(connected))
            .switched(connected)
            .onclick(presses.connected.clone())
        });

        let connected_row = look.connected.map(|connected| {
            MenuRow::new(
                "strip-connected-menu",
                connected_icon(connected),
                connected_hint(connected),
                self.l10n.text("strip-connected"),
                presses.connected.clone(),
            )
            .toggle(connected)
            .render()
        });

        let disconnected_mark = (look.connected == Some(false)).then(|| {
            let hint = connected_hint(false);

            html! {
                <icon
                    name="link-slash"
                    class={class::STRIP_DISCONNECTED}
                    data-test="strip-disconnected"
                    role="img"
                    aria-label={self.l10n.text("strip-disconnected")}
                    title={hint}
                />
            }
        });

        let shown_press = look.shown.map(|shown| StripPress {
            purpose: class::STRIP_EYE,
            test: "strip-shown",
            on_strip: "strip-edit-shown",
            icon: if shown { "eye" } else { "eye-slash" },
            hint: self
                .l10n
                .text(if shown {
                    "strip-hide-hint"
                } else {
                    "strip-show-hint"
                })
                .into(),
            onclick: presses.shown.clone(),
            active: shown,
            danger: false,
        });

        let remove_press = look.removable.then(|| StripPress {
            purpose: class::REMOVE,
            test: "strip-remove",
            on_strip: "strip-edit-remove",
            icon: "trash",
            hint: AttrValue::from(
                self.l10n
                    .msg("strip-remove-hint", &args([("name", look.name.as_str())])),
            ),
            onclick: presses.arm_remove.clone(),
            active: self.confirm_remove,
            danger: true,
        });

        let places = Places::of(&self.global, target);

        let go = |place: Place| link.callback(move |_: MouseEvent| Msg::Go(place));

        let config_press = StripPress {
            purpose: class::STRIP_PRESS,
            test: places.settings.test(),
            on_strip: "strip-edit-config",
            icon: places.settings.icon(),
            hint: self.l10n.text(places.settings.hint()).into(),
            onclick: presses.config.clone(),
            active: false,
            danger: false,
        };

        let wiring =
            |place: Option<Place>| place.map(|place| place.row(&self.l10n, go(place)).render());

        let routes_in = wiring(places.links_in);
        let routes_out = wiring(places.links_out);
        let routes_chain = wiring(places.effects.filter(|_| hosts_chain));
        let rules = wiring(places.rules);

        let watch = target.watchable(&self.global).map(|watching| {
            let watched = self.watched(watching);

            MenuRow::new(
                "watch-midi",
                WindowKind::MidiMonitor(None).icon(),
                self.l10n.text(watch_hint(watching)),
                self.l10n.text(match watched {
                    true => "strip-watch-midi-off",
                    false => "strip-watch-midi-on",
                }),
                presses.watch.clone(),
            )
            .active(watched)
            .render()
        });

        let raw = places.stored.glyph(&self.l10n, go(places.stored)).render();

        let strip_presses = look.editing.then(|| {
            let mut blocks = Vec::new();

            blocks.extend(shown_press.as_ref().map(StripPress::block));

            blocks.extend(
                remove_press
                    .as_ref()
                    .map(|press| press.block().anchor(self.strip_remove_anchor.clone())),
            );

            block_row_of(blocks, classes!(class::STRIP_EDIT_PRESSES))
        });

        let receives = look.receives.map(|enabled| {
            let title = self.l10n.text(match (target, enabled) {
                (StripTarget::Dca(_), _) => "strip-connect-show",
                (_, true) => "strip-receives-show",
                (_, false) => "strip-receives-none",
            });

            let name = self.l10n.text(match target {
                StripTarget::Dca(_) => "strip-connect-name",
                _ => "strip-receives-name",
            });

            MenuRow::new(
                "receives",
                "adjustments-vertical",
                title,
                name,
                presses.receives.clone(),
            )
            .disabled(!enabled)
            .render()
        });

        let sends = look.sends.map(|enabled| {
            let title = self.l10n.text(match (target, enabled) {
                (_, true) => "strip-sends-show",
                (StripTarget::Dca(_), false) => "strip-sends-none-dca",
                (_, false) => "strip-sends-none",
            });

            MenuRow::new(
                "sends",
                "adjustments-vertical",
                title,
                self.l10n.text("strip-sends-name"),
                presses.sends.clone(),
            )
            .disabled(!enabled)
            .render()
        });

        let plugins = target.host().map(|_| {
            let count = look.enabled_plugins;

            let title = if hosts_chain {
                AttrValue::from(self.l10n.msg("strip-fx", &args([("count", count)])))
            } else {
                nothing_reaches.clone().into()
            };

            Block::new(class::PLUGINS, "plugins", title)
                .body(html! {
                    <>
                        <span>{self.l10n.text("strip-fx-label")}</span>
                        <span class={class::PLUGIN_COUNT}>{count}</span>
                    </>
                })
                .pressed(look.plugins_open && hosts_chain)
                .unavailable(!hosts_chain)
                .onclick(presses.plugins.clone())
        });

        let switches = look.fader.map(|fader| {
            let mute = Block::new(class::MUTE, "mute", self.l10n.text("strip-mute"))
                .body(html! { { self.l10n.text("strip-mute-label") } })
                .pressed(fader.mute)
                .address(
                    ControlAddress::Strip {
                        strip: target.strip(),
                        control: StripControl::Mute,
                    },
                    &self.global,
                )
                .onclick(presses.mute.clone());

            let solo = Block::new(class::SOLO, "solo", self.l10n.text("strip-solo"))
                .body(html! { { self.l10n.text("strip-solo-label") } })
                .pressed(fader.solo)
                .address(
                    ControlAddress::Strip {
                        strip: target.strip(),
                        control: StripControl::Solo,
                    },
                    &self.global,
                )
                .onclick(presses.solo.clone());

            [mute, solo]
        });

        let record = look.record.map(|record| {
            let title = if usable {
                self.l10n.text("strip-record")
            } else {
                nothing_reaches.clone()
            };

            Block::new(class::RECORD, "strip-arm", title)
                .icon("record-circle")
                .pressed(record && usable)
                .unavailable(!usable)
                .address(
                    ControlAddress::Strip {
                        strip: target.strip(),
                        control: StripControl::Record,
                    },
                    &self.global,
                )
                .onclick(presses.record.clone())
        });

        let analyze = {
            let live = signal && usable;

            let title = if usable {
                self.l10n.text("strip-analyze")
            } else {
                nothing_reaches.clone()
            };

            let block = Block::new(class::ANALYZE, "analyze", title)
                .icon("chart-bar")
                .pressed(look.analyze && live)
                .address(
                    ControlAddress::Strip {
                        strip: target.strip(),
                        control: StripControl::Analyze,
                    },
                    &self.global,
                )
                .unavailable(!live);

            if live {
                block.onclick(presses.analyze.clone())
            } else {
                block
            }
        };

        let meter_effects = look.meters.is_some();

        let meter = match (look.meters, look.meter) {
            (Some(meters), _) => Some(html! {
                <TapSetSelect
                    current={meters}
                    prompt={tap_prompt.clone()}
                    menu_headed=false
                    disabled={!usable}
                    address={ControlAddress::Strip { strip: target.strip(), control: StripControl::Tap }}
                    test="meter-tap"
                    class={class::MENU_SELECT}
                    soft=false
                    onchange={presses.set_meters.clone()} />
            }),
            (None, Some(meter)) => Some(html! {
                <TapSelect
                    current={meter}
                    effects=false
                    prompt={tap_prompt.clone()}
                    menu_headed=false
                    disabled={!usable}
                    address={ControlAddress::Strip { strip: target.strip(), control: StripControl::Tap }}
                    test="meter-tap"
                    class={class::MENU_SELECT}
                    soft=false
                    onchange={presses.set_meter.clone()} />
            }),
            (None, None) => None,
        };

        let source = look.source.map(|source| {
            html! {
                <TapSelect
                    current={source}
                    prompt={source_prompt.clone()}
                    menu_headed=false
                    disabled={!usable}
                    test="source-tap"
                    class={class::MENU_SELECT}
                    soft=false
                    onchange={presses.set_source.clone()} />
            }
        });

        let rail_taps = look.source.map(|source| {
            let address = ControlAddress::Strip {
                strip: target.strip(),
                control: StripControl::Tap,
            };

            let meter = match (look.meters, look.meter) {
                (Some(meters), _) => Some(html! {
                    <TapSetSelect
                        current={meters}
                        prompt={tap_prompt.clone()}
                        help={self.l10n.text("config-meter-hint-effects")}
                        disabled={!usable}
                        {address}
                        purpose={class::METER_TAP}
                        block_test="meter-tap"
                        onchange={presses.set_meters.clone()} />
                }),
                (None, Some(meter)) => Some(html! {
                    <TapSelect
                        current={meter}
                        effects=false
                        prompt={tap_prompt.clone()}
                        help={self.l10n.text("config-meter-hint")}
                        disabled={!usable}
                        {address}
                        purpose={class::METER_TAP}
                        block_test="meter-tap"
                        onchange={presses.set_meter.clone()} />
                }),
                (None, None) => None,
            };

            html! {
                <block-row class={classes!(class::SEGMENTED, class::MENU_ROW)}>
                    {meter}
                    <TapSelect
                        current={source}
                        prompt={source_prompt.clone()}
                        help={self.l10n.text("strip-source-tap-hint")}
                        disabled={!usable}
                        purpose={class::SOURCE_TAP}
                        block_test="source-tap"
                        onchange={presses.set_source.clone()} />
                </block-row>
            }
        });

        let chain = if let Some(host) = target.host() {
            let carried = self.carry.get();
            let lifted = carried.filter(|c| c.from == host).map(|c| c.plugin_id);

            let adding = (look.editing || look.plugins_open) && hosts_chain;

            // A slot wears one glyph beside its tag, never two: the power
            // button at rest, the bin while the chain is being arranged. At the
            // default strip width a second glyph leaves the tag less room than
            // the three characters its translators are promised.
            let slot = |plugin: &ChainSlot| {
                let id = plugin.id;
                let enabled = plugin.enabled;

                let onpower = link.callback(move |e: MouseEvent| {
                    e.stop_propagation();
                    Msg::TogglePluginEnabled(id)
                });

                let onopen = link.callback(move |_: MouseEvent| Msg::TogglePlugins(Some(id)));

                let onremove = link.callback(move |e: MouseEvent| {
                    e.stop_propagation();
                    Msg::ArmRemovePlugin(id)
                });

                let oncontextmenu = link.callback(move |e: MouseEvent| {
                    e.prevent_default();
                    e.stop_propagation();
                    Msg::OpenPluginMenu(Some(id))
                });

                let title = self.l10n.msg(
                    if adding {
                        "strip-chain-slot-arranging"
                    } else if enabled {
                        "strip-chain-slot-engaged"
                    } else {
                        "strip-chain-slot-bypassed"
                    },
                    &args([
                        ("effect", plugin.title.as_str()),
                        (
                            "position",
                            self.l10n
                                .text(if plugin.post_fader {
                                    "strip-chain-after-fader"
                                } else {
                                    "strip-chain-before-fader"
                                })
                                .as_ref(),
                        ),
                    ]),
                );

                let side = if plugin.post_fader {
                    class::POST_FADER
                } else {
                    class::PRE_FADER
                };

                let ondragstart = link.callback(move |event: DragEvent| {
                    if let Some(transfer) = event.data_transfer() {
                        transfer.set_effect_allowed("copyMove");
                        _ = transfer.set_data("text/plain", "effect");
                    }

                    Msg::ChainDragStart(id)
                });

                let ondragend = presses.chain_drag_end.clone();

                let power = ControlAddress::Plugin {
                    host,
                    plugin: id,
                    control: api::PluginControl::Enabled,
                };

                let anchor = if self.plugin_menu == Some(id) {
                    self.plugin_menu_anchor.clone()
                } else if self.confirm_remove_plugin == Some(id) {
                    self.remove_plugin_anchor.clone()
                } else {
                    NodeRef::default()
                };

                html! {
                    <chain-slot
                        key={format!("{id}")}
                        class={classes!(
                            side,
                            (!enabled).then_some(class::BYPASSED),
                            (lifted == Some(id)).then_some(class::DRAGGING),
                        )}
                        {title}
                        role="button"
                        tabindex="0"
                        draggable="true"
                        onclick={onopen}
                        onkeydown={press()}
                        {oncontextmenu}
                        ref={anchor}
                        {ondragstart}
                        {ondragend}
                        data-test="plugin-slot"
                        data-kind={plugin.kind.short()}
                    >
                        if adding {
                            <InlineToggle
                                class={classes!(class::CHAIN_REMOVE, class::CHAIN_SLOT_GLYPH)}
                                test="plugin-remove"
                                title={self.l10n.text("config-remove")}
                                onclick={onremove}
                            >
                                <icon name="trash" />
                            </InlineToggle>
                        } else {
                            <InlineToggle
                                class={classes!(class::CHAIN_POWER, class::CHAIN_SLOT_GLYPH)}
                                control={power.to_string()}
                                pressed={enabled}
                                onclick={onpower}
                            >
                                <icon name="power" />
                            </InlineToggle>
                        }
                        <span class={class::CHAIN_NAME}>{plugin.tag.clone()}</span>
                    </chain-slot>
                }
            };

            let zone = |insertion: Insertion, position: u32| {
                let ondragover = link.callback(move |event: DragEvent| {
                    event.prevent_default();
                    event.stop_propagation();

                    let over = Over::of(&event, insertion, position);

                    if let Some(data) = event.data_transfer() {
                        data.set_drop_effect(over.drop_effect());
                    }

                    Msg::ChainHoverDrop(over)
                });

                let ondragleave =
                    link.callback(move |_: DragEvent| Msg::ChainLeaveDrop(insertion, position));

                let ondrop = link.callback(move |event: DragEvent| {
                    event.prevent_default();
                    event.stop_propagation();
                    Msg::ChainDrop(Over::of(&event, insertion, position))
                });

                let picking = self.chain_add == Some((insertion.to_chain(), position));

                let onclick = adding.then(|| {
                    link.callback(move |event: MouseEvent| {
                        event.stop_propagation();
                        Msg::OpenAdd(Some((insertion, position)))
                    })
                });

                let aimed = self
                    .chain_over
                    .filter(|over| over.is_at(insertion, position));

                html! {
                    <chain-drop
                        class={classes!(
                            if insertion.is_post_fader() { class::POST_FADER } else { class::PRE_FADER },
                            aimed.map(|_| class::TARGET),
                            aimed
                                .filter(|over| over.transfer == Transfer::Copy)
                                .map(|_| class::COPYING),
                            picking.then_some(class::PICKING),
                        )}
                        ref={if picking { self.add_anchor.clone() } else { Default::default() }}
                        title={adding.then(|| self.l10n.msg("fx-add-here", &args([
                            ("position", self.l10n.text(if insertion.is_post_fader() {
                                "strip-chain-after-fader"
                            } else {
                                "strip-chain-before-fader"
                            }).as_ref()),
                        ])))}
                        role={adding.then_some("button")}
                        tabindex={adding.then_some("0")}
                        {ondragover}
                        {ondragleave}
                        {ondrop}
                        onclick={onclick.unwrap_or_default()}
                        onkeydown={adding.then(press)}
                        data-test="plugin-drop-zone"
                    >
                        if adding {
                            <icon name="plus" class={class::CHAIN_ADD} aria-hidden="true" />
                        }
                    </chain-drop>
                }
            };

            // The fader's marker is held to what a plugin's slot has room for:
            // a glyph of the same size and a three-letter tag beside it.
            let fader = html! {
                <chain-slot class={class::CHAIN_FADER} title={self.l10n.text("strip-chain-fader-hint")} data-test="chain-fader">
                    <span class={class::CHAIN_SLOT_GLYPH} aria-hidden="true">
                        <icon name="adjustments-vertical" />
                    </span>
                    <span class={class::CHAIN_NAME}>{self.l10n.text("strip-chain-fader-tag")}</span>
                </chain-slot>
            };

            let mut rail = Vec::new();

            for (insertion, post_fader) in
                [(Insertion::PreFader, false), (Insertion::PostFader, true)]
            {
                if post_fader {
                    rail.push(fader.clone());
                }

                let mut position = 0;

                for plugin in look.chain.iter().filter(|p| p.post_fader == post_fader) {
                    rail.push(zone(insertion, position));
                    rail.push(slot(plugin));
                    position += 1;
                }

                rail.push(zone(insertion, position));
            }

            let picker = self.chain_add.map(|(insertion, position)| {
                let sources_only =
                    super::plugin_picker::sources_only(&self.global, host, insertion, position);
                let stereo = super::plugin_picker::takes_stereo(&self.global, host);
                html! {
                    <PluginPicker
                        anchor={self.add_anchor.clone()}
                        l10n={self.l10n.clone()}
                        {insertion}
                        {sources_only}
                        {stereo}
                        on_close={presses.close_add.clone()}
                        on_pick={presses.add.clone()}
                    />
                }
            });

            // While arranging, the widened gaps grow the chain's row rather
            // than scroll the chain: a classic scrollbar would take its width
            // from every slot and cut the tags short. At rest the row takes
            // the same share on every strip, so the rows below it stay in
            // line, and a longer chain scrolls behind a thin scrollbar that
            // leaves room for a three-letter tag.
            html! {
                <>
                    <div class={classes!(
                        stack(Gap::None),
                        class::CHAIN,
                        self.carry.is_carrying().then_some(class::DRAGGING),
                        adding.then_some(class::ADDING),
                    )}>
                        {for rail}
                    </div>
                    {picker}
                </>
            }
        } else {
            html! { <div class={classes!(stack(Gap::None), class::CHAIN, class::EMPTY)} /> }
        };

        let classes = classes!(
            match look.reorder {
                Some(Reorder::Source) => Some(class::DRAGGING),
                Some(Reorder::Target) => Some(class::DROP_TARGET),
                Some(Reorder::Idle) | None => None,
            },
            look.shown
                .is_some_and(|shown| !shown)
                .then_some(class::HIDDEN),
            (look.connected == Some(false)).then_some(class::DISCONNECTED),
        );

        let name_band = {
            let name = look.name.clone();

            let mut title = match &look.feeds {
                Some(feeds) => self.l10n.msg(
                    "strip-name-feeding",
                    &args([("name", feeds.from.as_str()), ("bus", feeds.into.as_str())]),
                ),
                None => name.clone(),
            };

            let movable = look.reorder.is_some();

            title.push_str(&self.l10n.text("strip-menu"));

            if movable {
                title.push_str(&self.l10n.text("strip-name-drag"));
            }

            let ondragstart = presses.drag_start.clone();
            let ondragend = presses.drag_end.clone();

            html! {
                <Channel
                    {title}
                    draggable={movable}
                    {ondragstart}
                    {ondragend}
                    style={look.style}
                    source={target.sample()}
                    node_ref={self.menu_anchor.clone()}
                    oncontextmenu={presses.menu.clone()}
                    ondblclick={presses.config.clone()}
                    data_test="strip-menu"
                >
                    {disconnected_mark}
                    <span>{name.clone()}</span>
                </Channel>
            }
        };

        let onresizedown = {
            let grip = self.grip.clone();
            let units = look.width;

            link.batch_callback(move |e: PointerEvent| {
                if e.button() != 0 {
                    return None;
                }

                e.prevent_default();
                e.stop_propagation();

                let element = grip.cast::<web_sys::HtmlElement>()?;
                _ = element.set_pointer_capture(e.pointer_id());

                Some(Msg::ResizeGrab(
                    e.pointer_id(),
                    f64::from(e.client_x()),
                    units,
                ))
            })
        };

        let onresizemove = link.batch_callback(|e: PointerEvent| {
            if e.buttons() == 0 {
                return None;
            }

            Some(Msg::ResizeMove(e.pointer_id(), f64::from(e.client_x())))
        });

        let onresizeup = link.callback(|_: PointerEvent| Msg::ResizeRelease);

        let (ondragover, ondrop) = match look.reorder.filter(|_| !self.carry.is_carrying()) {
            Some(_) => (Some(presses.drag_over.clone()), Some(presses.drop.clone())),
            None => (None, None),
        };

        let unary_gain = presses.unary.clone();
        let type_gain = presses.type_gain.clone();
        let gain_display =
            gain::to_db(gain::to_gain(self.gain.get(), gain::FADER_STEPS)).to_string();

        let trim = |compact: bool| {
            look.trim.map(|value| {
                html! {
                    <Rotary
                        {compact}
                        name={self.l10n.text("strip-trim")}
                        label={self.l10n.text("strip-trim-label")}
                        readout={Readout::TrimDb}
                        address={Some(ControlAddress::Strip { strip: target.strip(), control: StripControl::Trim })}
                        value={gain::trim_from_gain(value)}
                        min={gain::TRIM_MIN}
                        max={gain::TRIM_MAX}
                        step={10}
                        disabled={ctx.props().disabled || !usable}
                        title={(!usable).then(|| nothing_reaches.clone())}
                        onchange={presses.trim.clone()} />
                }
            })
        };

        let output_gain = |compact: bool| {
            look.output_gain.map(|value| {
                html! {
                    <Rotary
                        {compact}
                        name={self.l10n.text("strip-output-gain")}
                        label={self.l10n.text("strip-output-gain-label")}
                        readout={Readout::TrimDb}
                        address={Some(ControlAddress::Strip { strip: target.strip(), control: StripControl::OutputGain })}
                        value={gain::trim_from_gain(value)}
                        min={gain::TRIM_MIN}
                        max={gain::TRIM_MAX}
                        step={10}
                        disabled={ctx.props().disabled || !usable}
                        title={(!usable).then(|| nothing_reaches.clone())}
                        onchange={presses.output_gain.clone()} />
                }
            })
        };

        let balance = |compact: bool| {
            look.balance.map(|value| {
                html! {
                    <Rotary
                        {compact}
                        name={self.l10n.text("strip-balance")}
                        label={self.l10n.text("strip-balance-label")}
                        readout={Readout::Balance}
                        address={Some(ControlAddress::Strip { strip: target.strip(), control: StripControl::Balance })}
                        value={gain::balance_from_value(value)}
                        min={gain::BALANCE_MIN}
                        max={gain::BALANCE_MAX}
                        disabled={ctx.props().disabled || !usable}
                        title={(!usable).then(|| nothing_reaches.clone())}
                        onchange={presses.balance.clone()} />
                }
            })
        };

        let knobs = (look.trim.is_some() || look.output_gain.is_some() || look.balance.is_some())
            .then(|| {
                html! {
                    <block-row class={classes!(class::SEGMENTED, class::MENU_KNOBS)}>
                        {trim(true)}
                        {output_gain(true)}
                        {balance(true)}
                    </block-row>
                }
            });

        let polarity = look
            .polarity
            .into_iter()
            .flat_map(|polarity| {
                let channels = look.channels;
                let l10n = self.l10n.clone();
                let link = link.clone();
                let why = nothing_reaches.clone();

                (0..channels).map(move |channel| {
                    let inverted = polarity.inverted(channel);

                    let name = channel_name(channels, channel, &l10n);

                    let title = l10n.msg(
                        if inverted {
                            "strip-polarity-restore"
                        } else {
                            "strip-polarity-invert"
                        },
                        &args([("channel", &*name)]),
                    );

                    Block::new(
                        class::POLARITY,
                        "polarity",
                        if usable {
                            AttrValue::from(title)
                        } else {
                            why.clone().into()
                        },
                    )
                    .icon(if inverted {
                        "minus-circle"
                    } else {
                        "ellipsis-horizontal-circle"
                    })
                    .pressed(inverted && usable)
                    .unavailable(!usable)
                    .address(
                        ControlAddress::Strip {
                            strip: target.strip(),
                            control: StripControl::Polarity { channel },
                        },
                        &self.global,
                    )
                    .onclick(
                        link.callback(move |_: MouseEvent| Msg::SetPolarity(channel, !inverted)),
                    )
                })
            })
            .collect::<Vec<_>>();

        let confirm = self.confirm_remove.then(|| {
            html! {
                <Confirm
                    prompt={self.l10n.text("strip-remove-prompt")}
                    cost={self.l10n.msg(
                        "strip-remove-cascade",
                        &args([("name", look.name.as_str())]),
                    )}
                    action={self.l10n.text("strip-remove")}
                    anchor={match self.menu_open {
                        true => self.remove_anchor.clone(),
                        false => self.strip_remove_anchor.clone(),
                    }}
                    onconfirm={presses.confirm_remove.clone()}
                    oncancel={presses.dismiss_remove.clone()}
                    test="strip-remove-confirm"
                />
            }
        });

        let plugin_confirm = self.confirm_remove_plugin.and_then(|id| {
            let plugin = look.chain.iter().find(|p| p.id == id)?;

            Some(html! {
                <Confirm
                    prompt={self.l10n.text("fx-remove-prompt")}
                    cost={self.l10n.msg(
                        "fx-remove-cost",
                        &args([("effect", plugin.title.as_str())]),
                    )}
                    action={self.l10n.text("fx-remove")}
                    anchor={self.remove_plugin_anchor.clone()}
                    onconfirm={presses.confirm_remove_plugin.clone()}
                    oncancel={presses.dismiss_remove_plugin.clone()}
                    test="plugin-remove-confirm"
                />
            })
        });

        let plugin_menu = self.plugin_menu.map(|id| {
            let onremove = link.callback(move |_: MouseEvent| Msg::ArmRemovePlugin(id));

            html! {
                <ContextMenu
                    icon="puzzle-piece"
                    prompt={self.l10n.text("fx-slot-menu")}
                    anchor={self.plugin_menu_anchor.clone()}
                    on_close={presses.close_plugin_menu.clone()}
                >
                    <sockel::MenuItem icon={html! { <icon name="trash" class={class::DANGER} /> }} danger=true testid="plugin-menu-remove" onclick={onremove}>{self.l10n.text("fx-remove")}</sockel::MenuItem>
                </ContextMenu>
            }
        });

        let glyph_bar = html! {
            <menu-group class={class::SEGMENTED}>
                {for record.clone().map(Block::render)}
                {config_press.row().render()}
                {raw}
                {for shown_press.as_ref().map(|press| press.row().render())}
                {for remove_press.as_ref().map(|press| {
                    press.row().anchor(self.remove_anchor.clone()).render()
                })}
            </menu-group>
        };
        let menu_polarity = polarity.clone();
        let menu_knobs = knobs;

        let readouts = if notes_only && signal {
            Some(html! {
                <div class={stack(Gap::None)} data-test="readouts">
                    <MidiReadout
                        sample_source={target.sample()}
                        class={classes!(class::STRIP_READING, (!signal).then_some(class::UNAVAILABLE))} />
                </div>
            })
        } else if look.fader.is_some() {
            // The level is a setting and greys with the fader it belongs to;
            // the peak is a measurement and needs a signal to measure, which a
            // DCA does not have at all.
            let unset = classes!(
                class::STRIP_READING,
                (!usable).then_some(class::UNAVAILABLE)
            );
            let unread = classes!(
                class::STRIP_READING,
                (!signal || !usable).then_some(class::UNAVAILABLE)
            );

            Some(html! {
                <div class={stack(Gap::None)} data-test="readouts">
                    <ValueField<u32>
                        test="position"
                        class={unset}
                        field_class={class::STRIP_VALUE}
                        disabled={!usable}
                        title={match usable {
                            true => self.l10n.text("strip-gain-unity"),
                            false => nothing_reaches.clone(),
                        }}
                        reading={AttrValue::from(gain_display)}
                        onpress={unary_gain}
                        menu={self.l10n.text("strip-gain-type")}
                        parse={Callback::from(|typed: AttrValue| {
                            gain::parse_position(&typed)
                        })}
                        oncommit={type_gain} />

                    <PeakReadout
                        sample_source={target.sample()}
                        class={unread}
                        title={self.l10n.text("strip-peak")} />
                </div>
            })
        } else {
            None
        };

        // Several taps are drawn a meter each, in signal order; one is drawn as
        // the strip's own meter.
        let taps = match (target.host(), look.meters) {
            (Some(host), Some(meters)) if meters.iter().nth(1).is_some() => {
                meters.iter().map(|tap| (host, tap)).collect::<Vec<_>>()
            }
            _ => Vec::new(),
        };
        let extra_taps = if look.audio_meter {
            taps.len().saturating_sub(1)
        } else {
            0
        };

        let controls = html! {
            <controls>
                <meters class={classes!(
                    (look.channels < 2 && taps.is_empty()).then_some(class::MONO),
                    (!taps.is_empty()).then_some(class::TAPS),
                )}>
                    if look.audio_meter && taps.is_empty() {
                        { for (0..look.channels.max(1)).map(|channel| html! {
                            <Meter
                                sample_source={target.sample()}
                                channel={channel}
                                midi=false
                                class={classes!((!signal).then_some(class::UNAVAILABLE))} />
                        }) }
                    }

                    if look.audio_meter {
                        { for taps.iter().map(|&(host, tap)| html! {
                            <meter-tap
                                key={tap.short()}
                                class={classes!((look.channels < 2).then_some(class::MONO))}
                                title={self.l10n.text(tap.label())}
                                data-test="meter-tap-group"
                                data-tap={tap.short()}
                            >
                                { for (0..look.channels.max(1)).map(|channel| html! {
                                    <Meter
                                        sample_source={SampleSource::Tap(host, tap)}
                                        channel={channel}
                                        midi=false
                                        class={classes!((!signal).then_some(class::UNAVAILABLE))} />
                                }) }
                                <span class={classes!(class::TAP, class::METER_TAP_LABEL, format!("livemix-{}", tap.short()))} />
                            </meter-tap>
                        }) }
                    }

                    if look.midi_meter {
                        <Meter
                            sample_source={target.sample()}
                            channel={0usize}
                            midi=true
                            class={classes!((!signal).then_some(class::UNAVAILABLE))} />
                    }
                </meters>

                if look.fader.is_some() {
                    <Fader
                        value={self.gain.get() as i32}
                        min={0}
                        max={MAX as i32}
                        detent={gain::UNARY as i32}
                        scale={Scale::Fader}
                        notch={NOTCH}
                        disabled={ctx.props().disabled || !usable}
                        title={match usable {
                            true => AttrValue::default(),
                            false => nothing_reaches.clone().into(),
                        }}
                        address={Some(ControlAddress::Strip { strip: target.strip(), control: StripControl::Gain })}
                        onchange={presses.set_gain.clone()} />
                }
            </controls>
        };

        let has_chain = target.host().is_some();

        let drawn = |widget: StripWidget| -> Option<Html> {
            Some(match widget {
                StripWidget::Link => block_row([link_row.clone()?]),
                StripWidget::Connected => block_row([connected_block.clone()?]),
                StripWidget::Taps => rail_taps.clone()?,
                StripWidget::Chain if has_chain => html! {
                    <>
                        {block_row(plugins.clone())}
                        {chain.clone()}
                    </>
                },
                StripWidget::Chain => chain.clone(),
                StripWidget::Switches => {
                    block_row_of(switches.clone()?, classes!(class::STRIP_SWITCHES))
                }
                StripWidget::Arm => block_row([record.clone()?]),
                StripWidget::Polarity if polarity.is_empty() => return None,
                StripWidget::Polarity => menu_row_middle(polarity.clone()),
                StripWidget::Trim => html! {
                    <block-row class={class::SEGMENTED}>
                        {trim(false).or_else(|| output_gain(false))?}
                    </block-row>
                },
                StripWidget::Balance => html! {
                    <block-row class={class::SEGMENTED}>{balance(false)?}</block-row>
                },
                StripWidget::Fader => html! {
                    <>
                        {readouts.clone()}
                        {controls.clone()}
                    </>
                },
                StripWidget::Analyze => block_row([analyze.clone()]),
            })
        };

        let rows = look
            .layout
            .rows()
            .iter()
            .map(|row| {
                let mut grow = None;
                let mut cells = Vec::new();
                let mut adding = false;

                for cell in row.cells() {
                    let Some(widget) = *cell else {
                        continue;
                    };

                    let Some(drawn) = drawn(widget) else {
                        continue;
                    };

                    grow = grow.or_else(|| widget.grow());
                    adding |= widget == StripWidget::Chain
                        && (look.editing || look.plugins_open)
                        && hosts_chain;
                    // The chain hangs from its FX row with no gap between them.
                    let gap = if widget == StripWidget::Chain { Gap::None } else { Gap::Tight };
                    cells.push(
                        html! { <div class={classes!(stack(gap), class::STRIP_CELL)}>{drawn}</div> },
                    );
                }

                if cells.is_empty() {
                    return Html::default();
                }

                html! {
                    <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Stretch, nowrap: true, ..Default::default() }.classes(), class::STRIP_ROW, adding.then_some(class::ADDING))} data-grow={grow}>{for cells}</div>
                }
            })
            .collect::<Vec<_>>();

        let strip_menu = self.menu_open.then(|| {
            let wired = connected_row.is_some()
                || routes_in.is_some()
                || routes_out.is_some()
                || routes_chain.is_some()
                || rules.is_some();
            let mixers = receives.is_some() || sends.is_some();

            let meter_hint = self.l10n.text(if meter_effects {
                "config-meter-hint-effects"
            } else {
                "config-meter-hint"
            });

            html! {
                <ContextMenu
                    icon={target.icon()}
                    prompt={look.name.clone()}
                    anchor={self.menu_anchor.clone()}
                    on_close={presses.close_menu.clone()}
                >
                    {glyph_bar}

                    if wired {
                        <menu-label>{self.l10n.text("strip-wiring-title")}</menu-label>

                        <menu-group>
                            {for connected_row}
                            {for routes_in}
                            {for routes_out}
                            {for routes_chain}
                            {for rules}
                        </menu-group>
                    }

                    if mixers {
                        <menu-label>{self.l10n.text("strip-mixers-title")}</menu-label>

                        <menu-group>
                            {for receives}
                            {for sends}
                        </menu-group>
                    }

                    if watch.is_some() {
                        <menu-label>{self.l10n.text("strip-inspect-title")}</menu-label>

                        <menu-group>
                            {for watch}
                        </menu-group>
                    }

                    if look.polarity.is_some() {
                        <menu-label>{self.l10n.text("strip-polarity-title")}</menu-label>
                        {menu_row(menu_polarity)}
                    }

                    if menu_knobs.is_some() {
                        <menu-label>{self.l10n.text("strip-levels-title")}</menu-label>
                        {menu_knobs}
                    }

                    if meter.is_some() {
                        <menu-label>
                            {self.l10n.text("strip-meter-tap-title")}
                            <Help text={meter_hint} />
                        </menu-label>
                        {meter}
                    }

                    if source.is_some() {
                        <menu-label>
                            {self.l10n.text("strip-source-tap-heading")}
                            <Help text={self.l10n.text("strip-source-tap-hint")} />
                        </menu-label>
                        {source}
                    }
                </ContextMenu>
            }
        });

        html! {
            <>
            <strip
                data-test="strip"
                data-target-type={target.kind()}
                data-signal={notes_only.then_some("midi")}
                data-units={look.width.to_string()}
                style={format!("--strip-units: {}; --strip-taps: {extra_taps};", look.width)}
                class={classes}
                {ondragover}
                {ondrop}
            >
                {name_band}

                {strip_presses}

                { for rows }

                if look.editing {
                    <strip-grip
                        ref={self.grip.clone()}
                        class={classes!(self.resize.is_some().then_some(class::ACTIVE))}
                        data-test="strip-resize"
                        title={self.l10n.msg(
                            "strip-resize",
                            &args([("units", look.width.to_string())]),
                        )}
                        onpointerdown={onresizedown}
                        onpointermove={onresizemove}
                        onpointerup={onresizeup.clone()}
                        onpointercancel={onresizeup}
                    />
                }
            </strip>

            {confirm}
            {strip_menu}
            {plugin_menu}
            {plugin_confirm}
            </>
        }
    }
}

/// **One press a strip offers in two places**: a glyph row in its menu, and,
/// while the mixer is unlocked, a block on the strip itself. Which glyph, what
/// the hover says and what the press does are settled once here, because these
/// are one press drawn twice rather than two presses that happen to agree - and
/// two of them are only meaningful while a desk is being arranged, which is
/// exactly when the strip is the nearer of the two places to reach.
struct StripPress {
    purpose: &'static str,
    test: &'static str,
    on_strip: &'static str,
    icon: &'static str,
    hint: AttrValue,
    onclick: Callback<MouseEvent>,
    active: bool,
    danger: bool,
}

impl StripPress {
    fn row(&self) -> MenuRow {
        let row = MenuRow::glyph(
            self.test,
            self.icon,
            self.hint.clone(),
            self.onclick.clone(),
        )
        .active(self.active);

        if self.danger { row.danger() } else { row }
    }

    fn block(&self) -> Block {
        Block::new(self.purpose, self.on_strip, self.hint.clone())
            .icon(self.icon)
            .active(self.active)
            .onclick(self.onclick.clone())
    }
}

/// **What a watch press says it listens to**: a channel for a port, a bus for
/// a bus. A send or a direct strip watches the channel at its source, so it
/// says channel too.
pub(crate) fn watch_hint(watching: api::MidiWatchTarget) -> &'static str {
    match watching {
        api::MidiWatchTarget::Port { .. } => "strip-watch-midi",
        api::MidiWatchTarget::Bus { .. } => "strip-watch-midi-bus",
    }
}
